//! Source capability read model derived from confirmed work and publication markers.

use crate::timeline_service;
use domain::capability::{
    CapabilityKind, CapabilityMatrix, CapabilityProgress, CapabilityState, SourceCapability,
};
use domain::timeline::query::{TimelineProjectionSourceStatus, TimelineProjectionState};
use domain::{CaseId, DataSourcePlatform};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::repositories::source_capability_repo::{
    SourceCapabilityRepo, SourceCapabilityRow,
};
use persistence_sqlite::CaseReadAccess;
use std::collections::HashMap;
use std::path::Path;
use thiserror::Error;

mod attempt;
mod results;

#[derive(Debug, Error)]
pub enum CapabilityServiceError {
    #[error("capability database operation failed: {0}")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("timeline projection status failed: {0}")]
    Timeline(#[from] timeline_service::TimelineServiceError),
    #[error("processing run query failed: {0}")]
    Run(#[from] persistence_sqlite::repositories::structure_run_repo::RunRepoError),
    #[error("search publication query failed: {0}")]
    Search(#[from] crate::search_service::SearchError),
    #[error("confirmed processing receipt query failed: {0}")]
    Receipt(
        #[from] persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptError,
    ),
    #[error("processing receipt reference is invalid: {0}")]
    Reference(#[from] domain::evidence_lineage::EvidenceLineageError),
    #[error("data source not found in case: {0}")]
    SourceNotFound(String),
}

impl domain::error::ServiceErrorCategory for CapabilityServiceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::SourceNotFound(_) | Self::Reference(_) => {
                domain::error::ErrorCategory::Validation
            }
            Self::Database(_) => domain::error::ErrorCategory::Io,
            Self::Timeline(_) | Self::Run(_) | Self::Search(_) | Self::Receipt(_) => {
                domain::error::ErrorCategory::Internal
            }
        }
    }
}

/// Validate that a data source belongs to the active case before a retry or
/// cancel. Keeps the repository lookup out of the command layer (Stage 3).
pub fn ensure_source_belongs(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &CaseId,
    data_source_id: &str,
) -> Result<(), CapabilityServiceError> {
    let sources = DataSourceRepo::new(conn).find_by_case(case_id)?;
    if sources.iter().any(|source| source.id.0 == data_source_id) {
        Ok(())
    } else {
        Err(CapabilityServiceError::SourceNotFound(
            data_source_id.to_string(),
        ))
    }
}

/// Derive the per-source capability matrix at read time.
///
/// Catalog follows its publication state. Processing capabilities use their own
/// confirmed rows; timeline also exposes its native publication marker.
pub fn derive_capability_matrix(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
) -> Result<CapabilityMatrix, CapabilityServiceError> {
    let repo = DataSourceRepo::new(conn);
    let sources = repo.find_by_case(case_id)?;
    let mut capabilities = HashMap::<String, HashMap<String, SourceCapabilityRow>>::new();
    for row in SourceCapabilityRepo::new(conn).list_for_case(&case_id.0)? {
        if row.derived == 0 {
            capabilities
                .entry(row.data_source_id.clone())
                .or_default()
                .insert(row.capability.clone(), row);
        }
    }
    let mut out = Vec::with_capacity(sources.len() * 6);
    for source in &sources {
        let Some(storage) = repo.find_storage(&source.id)? else {
            continue;
        };
        let import_ready = matches!(storage.import_state.as_str(), "ready" | "ready_metadata");
        let metadata_only = storage.import_state == "ready_metadata";
        let platform = DataSourcePlatform::from_storage_str(Some(&storage.platform))
            .unwrap_or(DataSourcePlatform::Unknown);
        let supported = matches!(
            platform,
            DataSourcePlatform::Windows | DataSourcePlatform::Linux | DataSourcePlatform::Android
        );
        let timeline = timeline_service::read_source_status(case_root, &source.id)?;
        let mut confirmed = capabilities.remove(&source.id.0).unwrap_or_default();
        let mut results = results::confirmed(conn, &confirmed)?;
        let first_row = out.len();
        push_source_rows(
            &mut out,
            source.id.0.as_str(),
            (import_ready, metadata_only, supported),
            &timeline,
            &mut confirmed,
        )?;
        for row in &mut out[first_row..] {
            if let Some((receipt, digest)) = results.remove(row.capability.as_str()) {
                row.result_receipt = Some(receipt);
                row.result_sha256 = Some(digest);
            }
            if row.capability == CapabilityKind::Search
                && matches!(row.state, CapabilityState::Ready | CapabilityState::Partial)
                && !crate::search_service::publication::is_current(conn, case_root, &source.id)?
            {
                row.state = CapabilityState::Stale;
            }
            attempt::attach(conn, &case_id.0, row)?;
        }
    }
    Ok(CapabilityMatrix { sources: out })
}

/// Append the six capability rows for one source.
fn push_source_rows(
    out: &mut Vec<SourceCapability>,
    source_id: &str,
    facts: (bool, bool, bool),
    timeline: &TimelineProjectionSourceStatus,
    confirmed: &mut HashMap<String, SourceCapabilityRow>,
) -> Result<(), CapabilityServiceError> {
    let (import_ready, metadata_only, supported) = facts;
    let now = &chrono::Utc::now().to_rfc3339();
    let catalog_state = if import_ready {
        CapabilityState::Ready
    } else {
        CapabilityState::Pending
    };
    out.push(base_dto(
        source_id,
        CapabilityKind::Catalog,
        catalog_state,
        now,
        DerivedRowMeta {
            derived: true,
            ..Default::default()
        },
    ));
    for kind in [
        CapabilityKind::Search,
        CapabilityKind::Graph,
        CapabilityKind::PlatformFacts,
    ] {
        out.push(processing_dto(
            confirmed.remove(kind.as_str()),
            source_id,
            kind,
            now,
        )?);
    }

    out.push(timeline_dto(
        confirmed.remove("timeline"),
        source_id,
        timeline,
        now,
    )?);

    out.push(artifact_dto(
        confirmed.remove("artifacts"),
        source_id,
        supported,
        metadata_only,
        now,
    )?);
    Ok(())
}

fn processing_dto(
    confirmed: Option<SourceCapabilityRow>,
    source: &str,
    kind: CapabilityKind,
    now: &str,
) -> Result<SourceCapability, CapabilityServiceError> {
    if let Some(row) = confirmed {
        return row_dto(kind, row);
    }
    Ok(base_dto(
        source,
        kind,
        CapabilityState::Pending,
        now,
        DerivedRowMeta {
            derived: true,
            ..Default::default()
        },
    ))
}

fn timeline_dto(
    confirmed: Option<SourceCapabilityRow>,
    source: &str,
    marker: &TimelineProjectionSourceStatus,
    now: &str,
) -> Result<SourceCapability, CapabilityServiceError> {
    Ok(if let Some(row) = confirmed {
        row_dto(CapabilityKind::Timeline, row)?
    } else {
        let (state, detail, derived) = timeline_mapping(marker);
        base_dto(
            source,
            CapabilityKind::Timeline,
            state,
            now,
            DerivedRowMeta {
                detail,
                derived,
                ..Default::default()
            },
        )
    })
}

fn timeline_mapping(
    entry: &TimelineProjectionSourceStatus,
) -> (CapabilityState, Option<String>, bool) {
    if entry.updated_at.is_some() {
        match entry.state {
            TimelineProjectionState::Complete => (CapabilityState::Ready, None, false),
            TimelineProjectionState::Building => (CapabilityState::Running, None, false),
            TimelineProjectionState::Deferred => {
                (CapabilityState::Deferred, entry.reason.clone(), false)
            }
        }
    } else {
        (
            CapabilityState::Pending,
            Some("timeline projection state is missing".to_string()),
            true,
        )
    }
}

fn artifact_dto(
    confirmed: Option<SourceCapabilityRow>,
    source_id: &str,
    supported: bool,
    metadata_only: bool,
    now: &str,
) -> Result<SourceCapability, CapabilityServiceError> {
    if let Some(row) = confirmed {
        return row_dto(CapabilityKind::Artifacts, row);
    }
    let state = if metadata_only || !supported {
        CapabilityState::NotApplicable
    } else {
        CapabilityState::Pending
    };
    Ok(base_dto(
        source_id,
        CapabilityKind::Artifacts,
        state,
        now,
        DerivedRowMeta {
            derived: true,
            ..Default::default()
        },
    ))
}

/// Non-identity metadata for a derived matrix row; derived rows never carry
/// progress, so it is fixed to `None` by the constructor.
#[derive(Default)]
struct DerivedRowMeta {
    revision: i64,
    detail: Option<String>,
    error_code: Option<String>,
    derived: bool,
}

fn base_dto(
    source_id: &str,
    capability: CapabilityKind,
    state: CapabilityState,
    updated_at: &str,
    meta: DerivedRowMeta,
) -> SourceCapability {
    let DerivedRowMeta {
        revision,
        detail,
        error_code,
        derived,
    } = meta;
    SourceCapability {
        data_source_id: source_id.to_string(),
        capability,
        state,
        revision,
        progress: None,
        detail,
        error_code,
        derived,
        updated_at: updated_at.to_string(),
        active_attempt: None,
        result_receipt: None,
        result_sha256: None,
    }
}

fn row_dto(
    kind: CapabilityKind,
    row: SourceCapabilityRow,
) -> Result<SourceCapability, CapabilityServiceError> {
    let invalid = |error: String| {
        CapabilityServiceError::Database(persistence_sqlite::DbError::System(error))
    };
    let state = CapabilityState::from_storage_str(&row.state)
        .map_err(|error| invalid(error.to_string()))?;
    Ok(SourceCapability {
        data_source_id: row.data_source_id,
        capability: kind,
        state,
        revision: row.revision,
        progress: Some(CapabilityProgress {
            done: u64::try_from(row.progress_done).map_err(|error| invalid(error.to_string()))?,
            total: row
                .progress_total
                .map(u64::try_from)
                .transpose()
                .map_err(|error| invalid(error.to_string()))?,
            phase: row.phase,
        }),
        detail: row.detail,
        error_code: row.error_code,
        derived: row.derived != 0,
        updated_at: row.updated_at,
        active_attempt: None,
        result_receipt: None,
        result_sha256: None,
    })
}
