//! Persist task-confirmed capability decisions through control-plane repositories.

use crate::native_processing_service::ProcessingPublicationError;
use persistence_sqlite::repositories::SourceCapabilityRepo;
use persistence_sqlite::repositories::SourceCapabilityRow;
use persistence_sqlite::CaseWriteAccess;

use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;

pub(crate) const READY: &str = "ready";

/// Write (or upsert) a task-confirmed capability row for one source.
///
/// `derived = 0` marks the row as task-confirmed; revision is carried over and
/// only bumped on a transition into `ready`.
pub(crate) fn mark_capability(
    conn: &(impl CaseWriteAccess + ?Sized),
    case_id: &domain::CaseId,
    source_id: &domain::DataSourceId,
    capability: &str,
    state: &str,
    failure: Option<&CatalogBuildError>,
    receipt: Option<&domain::structure::SnapshotAnalysisReceipt>,
) -> Result<(), ProcessingPublicationError> {
    let repo = SourceCapabilityRepo::new(conn);
    let existing = repo.get(&case_id.0, &source_id.0, capability)?;
    let revision = match existing.as_ref() {
        Some(row)
            if state == READY
                && (row.state != READY
                    || receipt.is_some_and(|receipt| {
                        row.result_sha256.as_deref() != Some(receipt.output_sha256.as_str())
                    })) =>
        {
            row.revision + 1
        }
        Some(row) => row.revision,
        None => 0,
    };
    let row = SourceCapabilityRow {
        case_id: case_id.0.clone(),
        data_source_id: source_id.0.clone(),
        capability: capability.to_string(),
        state: state.to_string(),
        revision,
        progress_done: 0,
        progress_total: None,
        phase: None,
        detail: failure.map(ToString::to_string),
        error_code: failure.map(|error| error.persistence_code().to_string()),
        derived: 0,
        result_source_revision: receipt
            .map(|receipt| {
                i64::try_from(receipt.source_revision.revision).map_err(|_| {
                    ProcessingPublicationError::CountOutOfRange {
                        field: "source_revision",
                        value: receipt.source_revision.revision,
                    }
                })
            })
            .transpose()?,
        result_attempt_id: receipt.map(|receipt| receipt.attempt.attempt_id.clone()),
        result_owner_id: receipt.map(|receipt| receipt.attempt.owner.clone()),
        result_receipt_id: receipt.map(|receipt| receipt.id.clone()),
        result_sha256: receipt.map(|receipt| receipt.output_sha256.clone()),
        result_generation_name: None,
        updated_at: chrono::Utc::now().to_rfc3339(),
    };
    repo.upsert(&row)?;
    Ok(())
}
