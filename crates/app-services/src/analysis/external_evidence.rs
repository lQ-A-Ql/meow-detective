use domain::external_evidence::{
    ExternalEvidenceError, ExternalEvidenceManifest, ExternalEvidenceSetSummary,
};
use domain::{CaseId, ErrorCategory, ServiceErrorCategory};
use persistence_sqlite::{repositories::ExternalEvidenceRepo, CaseReadAccess, CaseWriteSession};

const MAX_MANIFEST_BYTES: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ExternalEvidenceServiceError {
    #[error("external evidence manifest exceeds the size limit")]
    ManifestTooLarge,
    #[error("invalid external evidence manifest JSON")]
    InvalidJson,
    #[error(transparent)]
    Manifest(#[from] ExternalEvidenceError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
}

impl ServiceErrorCategory for ExternalEvidenceServiceError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::Manifest(
                ExternalEvidenceError::OnlineConnectorUnsupported
                | ExternalEvidenceError::UnsupportedSchema,
            ) => ErrorCategory::Unsupported,
            Self::Manifest(_) | Self::InvalidJson | Self::ManifestTooLarge => {
                ErrorCategory::Validation
            }
            Self::Database(error) => ServiceErrorCategory::category(error),
        }
    }
}

pub fn register_external_evidence_manifest(
    connection: &mut CaseWriteSession,
    case_id: &CaseId,
    manifest_json: &str,
) -> Result<ExternalEvidenceSetSummary, ExternalEvidenceServiceError> {
    if manifest_json.len() > MAX_MANIFEST_BYTES {
        return Err(ExternalEvidenceServiceError::ManifestTooLarge);
    }
    let manifest = serde_json::from_str::<ExternalEvidenceManifest>(manifest_json)
        .map_err(|_| ExternalEvidenceServiceError::InvalidJson)?
        .validate()?;
    Ok(connection
        .with_immediate_tx(|tx| ExternalEvidenceRepo::insert(tx, &case_id.0, &manifest))?)
}

pub fn list_external_evidence_sets(
    connection: &(impl CaseReadAccess + ?Sized),
    case_id: &CaseId,
) -> persistence_sqlite::DbResult<Vec<ExternalEvidenceSetSummary>> {
    ExternalEvidenceRepo::list(connection, &case_id.0)
}
