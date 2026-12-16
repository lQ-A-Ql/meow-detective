use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::{CaseId, DataSourceId, NestedEvidenceLineage};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, nested_evidence_repo::NestedEvidenceRepo,
};
use persistence_sqlite::CaseReadAccess;
use thiserror::Error;

mod platform;
mod register;
pub use register::register_fixed_vhd_range;

pub struct NestedEvidenceMaterialized {
    pub result: domain::evidence_task::NestedMaterialized,
    pub probe: Option<evidence_access::datasource_service::ImageFilesystemProbe>,
}

#[derive(Debug, Error)]
pub enum NestedEvidenceError {
    #[error("nested evidence task cancelled")]
    Cancelled,
    #[error("database error: {0}")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("parent data source is not part of the active case")]
    WrongCase,
    #[error("nested evidence is not a supported fixed VHD")]
    UnsupportedFormat,
    #[error("nested range reader failed: {0}")]
    Reader(#[from] std::io::Error),
}

impl ServiceErrorCategory for NestedEvidenceError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::Database(_) | Self::Reader(_) => ErrorCategory::Io,
            Self::WrongCase => ErrorCategory::Security,
            Self::UnsupportedFormat => ErrorCategory::Unsupported,
            Self::Cancelled => ErrorCategory::Cancelled,
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        Some("Nested evidence operation failed")
    }
}

pub fn list_for_parent(
    conn: &(impl CaseReadAccess + ?Sized),
    _case_root: &std::path::Path,
    case_id: &CaseId,
    parent_revision: &domain::structure::SourceRevisionRef,
) -> Result<Vec<domain::evidence_task::NestedLineage>, NestedEvidenceError> {
    if parent_revision.case_id != case_id.0 {
        return Err(NestedEvidenceError::WrongCase);
    }
    let parent = DataSourceId(parent_revision.source_id.clone());
    if DataSourceRepo::new(conn).case_id(&parent)? != *case_id {
        return Err(NestedEvidenceError::WrongCase);
    }
    persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(conn)
        .require_current(parent_revision)?;
    let repository = NestedEvidenceRepo::new(conn);
    repository
        .find_by_parent(&parent)?
        .into_iter()
        .map(|value| {
            let derived = value
                .derived_data_source_id
                .as_ref()
                .ok_or(NestedEvidenceError::UnsupportedFormat)?;
            let reference = repository.parent_reference(derived)?;
            if reference.source() != Some(parent_revision) {
                return Err(NestedEvidenceError::WrongCase);
            }
            Ok(lineage(value, reference))
        })
        .collect()
}

fn lineage(
    value: NestedEvidenceLineage,
    parent_file_ref: domain::evidence_lineage::EvidenceRef,
) -> domain::evidence_task::NestedLineage {
    domain::evidence_task::NestedLineage {
        parent_file_ref,
        nested_file_path: value.nested_file_path,
        derived_data_source_id: value.derived_data_source_id.map(|v| v.0),
        offset: value.offset,
        length: value.length,
        probe_kind: value.probe_kind,
    }
}
