use domain::{
    structure::{StructureInputRef, TargetFailure},
    CaseId, DataSourceId, JobId,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    source_revision_repo::SourceRevisionRepo,
    storage_control_repo::{StorageControlRepo, StorageOperationState},
};
use rusqlite::Transaction;
use transport::CommandError;

use crate::import_pipeline::{runtime, setup};

use super::NativeCatalogError;

/// The run outcome caller verifies its owner and persisted failure in this transaction.
pub fn record_catalog_failure_in_transaction(
    transaction: &Transaction<'_>,
    case_id: &CaseId,
    input: &StructureInputRef,
    job_id: &JobId,
    failure: &TargetFailure,
) -> Result<(), NativeCatalogError> {
    failure
        .validate()
        .map_err(CommandError::from_service_error)?;
    let source_id = DataSourceId(input.source_id().into());
    let sources = DataSourceRepo::new(transaction);
    let storage = match sources.find_storage(&source_id)? {
        Some(storage) => storage,
        None if matches!(input, StructureInputRef::Intake { .. }) => return Ok(()),
        None => return Err(NativeCatalogError::SourceIdentity),
    };
    if sources.case_id(&source_id)? != *case_id {
        return Err(NativeCatalogError::SourceIdentity);
    }
    if let StructureInputRef::Registered { capture } = input {
        capture
            .validate()
            .map_err(|_| NativeCatalogError::SourceIdentity)?;
        if capture.source.case_id != case_id.0 {
            return Err(NativeCatalogError::SourceIdentity);
        }
        let revisions = SourceRevisionRepo::new(transaction);
        revisions.require_current(&capture.source)?;
        let (_, content) = revisions.current(&case_id.0, &source_id.0)?;
        if content.acquisition_id != capture.acquisition_id {
            return Err(NativeCatalogError::AcquisitionIdentity);
        }
    }
    if matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Ok(());
    }
    let operation_id =
        setup::register_source_import_operation(transaction, case_id, &source_id, job_id)?;
    let operation = StorageControlRepo::new(transaction)
        .find_operation(&operation_id)?
        .ok_or(NativeCatalogError::SourceIdentity)?;
    if matches!(storage.import_state.as_str(), "failed" | "cancelled")
        && matches!(
            operation.state,
            StorageOperationState::Failed | StorageOperationState::Cancelled
        )
        && operation.last_error_code.is_some()
    {
        return Ok(());
    }
    let encoded = serde_json::to_string(failure)?;
    let mut error = match failure {
        TargetFailure::Cancelled { .. } => CommandError::cancelled(encoded),
        TargetFailure::UnsupportedFeature { .. } => CommandError::unsupported(encoded),
        TargetFailure::CorruptMetadata { .. } => CommandError::parser(encoded),
        TargetFailure::Conflicted { .. } => CommandError::conflict(encoded),
        TargetFailure::DeadlineExceeded => CommandError::timeout(encoded),
        TargetFailure::IoUnavailable => CommandError::io(encoded),
        _ => CommandError::internal(encoded),
    };
    error.details = Some(Box::new(serde_json::to_value(failure)?));
    runtime::record_source_failure(transaction, case_id, &source_id, job_id, &error, true)?;
    Ok(())
}
