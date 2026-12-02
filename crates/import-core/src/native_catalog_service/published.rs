use std::{path::Path, sync::atomic::AtomicBool};

use domain::{structure::SourceCaptureRef, DataSourceId};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    source_meta_repo::SourceMetaRepo,
    source_revision_repo::SourceRevisionRepo,
    storage_control_repo::{StorageControlRepo, StorageOperationState},
};
use source_kernel::source_runtime::read_scope::SourceReadScope;

use crate::import_pipeline::context::ImportJobContext;

use super::{CatalogBuildResult, CatalogContent, NativeCatalogError};

const RESULT_KEY: &str = "native-catalog:publication-result:v1";
const MAX_RESULT_BYTES: usize = 256 * 1024;

pub fn published_catalog_result(
    connection: &rusqlite::Connection,
    case_root: &Path,
    capture: &SourceCaptureRef,
    cancel: &AtomicBool,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    check_active(cancel)?;
    let control = source_kernel::source_db::open_registered_source_db_read_only(
        connection,
        case_root,
        &DataSourceId(capture.source.source_id.clone()),
    )?;
    let stored = SourceMetaRepo::new(&control)
        .read(RESULT_KEY)?
        .ok_or(NativeCatalogError::CatalogResultUnavailable)?;
    if stored.len() > MAX_RESULT_BYTES {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    let result: CatalogBuildResult = serde_json::from_str(&stored)?;
    if result.capture != *capture {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    validate_published_catalog_result(&result, connection, case_root, cancel)?;
    Ok(result)
}

pub fn validate_published_catalog_result(
    result: &CatalogBuildResult,
    connection: &rusqlite::Connection,
    case_root: &Path,
    cancel: &AtomicBool,
) -> Result<(), NativeCatalogError> {
    check_active(cancel)?;
    let capture = &result.capture;
    SourceRevisionRepo::new(connection).require_current(&capture.source)?;
    let (_, content) = SourceRevisionRepo::new(connection)
        .current(&capture.source.case_id, &capture.source.source_id)?;
    let id = DataSourceId(capture.source.source_id.clone());
    let storage = DataSourceRepo::new(connection)
        .find_storage(&id)?
        .ok_or(NativeCatalogError::CatalogResultUnavailable)?;
    if content.acquisition_id != capture.acquisition_id
        || !matches!(storage.import_state.as_str(), "ready" | "ready_metadata")
        || domain::DataSourcePlatform::from_storage_str(Some(&storage.platform))
            .map_err(transport::CommandError::from_service_error)?
            != result.platform
    {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    let native = persistence_source::runtime::open_source_read_only(case_root, &id.0)?
        .catalog_handle(&id.0)?;
    let manifest = native.verified_catalog_manifest(&id.0, cancel)?;
    let control =
        source_kernel::source_db::open_registered_source_db_read_only(connection, case_root, &id)?;
    let stored = SourceMetaRepo::new(&control)
        .read(RESULT_KEY)?
        .ok_or(NativeCatalogError::CatalogResultUnavailable)?;
    if stored.len() > MAX_RESULT_BYTES
        || serde_json::from_str::<CatalogBuildResult>(&stored)? != *result
    {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    let operation = StorageControlRepo::new(connection)
        .find_operation(&result.publication.operation_id)?
        .ok_or(NativeCatalogError::CatalogResultUnavailable)?;
    if manifest != result.publication.manifest
        || native
            .source_root()
            .file_name()
            .and_then(|name| name.to_str())
            != Some(result.publication.generation.as_str())
        || result.publication.operation_id
            != crate::import_pipeline::source_import_operation_id(
                &id,
                &domain::JobId(result.publication.attempt_id.clone()),
            )
        || operation.state != StorageOperationState::Published
        || operation.case_id != capture.source.case_id
        || operation.source_id.as_deref() != Some(&id.0)
        || operation.attempt_id != result.publication.attempt_id
        || operation.expected_batch_digest.as_deref() != Some(&result.publication.batch_receipt)
        || manifest.projection_batch_digest != result.publication.batch_receipt
        || manifest.attempt_id != result.publication.attempt_id
        || manifest.source_id != id.0
    {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    let mut digest = [0; 32];
    hex::decode_to_slice(&result.publication.batch_receipt, &mut digest)
        .map_err(|_| NativeCatalogError::CatalogResultChanged)?;
    if !matches!(
        native.batch_receipt_state(&digest)?,
        persistence_source::fjall::BatchReceiptState::Present { .. }
    ) {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    match (&result.content, &result.namespace) {
        (CatalogContent::Filesystem, Some(locator)) if locator.source == capture.source => {
            locator.open(case_root)?.validate_current()?;
        }
        (CatalogContent::BlueStoreInventory | CatalogContent::StorageMember, None) => {}
        _ => return Err(NativeCatalogError::CatalogResultChanged),
    }
    check_active(cancel)
}

pub(super) fn save(
    ctx: &ImportJobContext<'_>,
    result: &CatalogBuildResult,
) -> Result<(), NativeCatalogError> {
    let encoded = serde_json::to_string(result)?;
    if encoded.len() > MAX_RESULT_BYTES {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    let scope = SourceReadScope::acquire(ctx.case_root, &result.capture.source)?;
    let control = ctx.source_connection()?;
    let _fence = scope.fence_connection(control);
    let transaction = control
        .unchecked_transaction()
        .map_err(persistence_sqlite::DbError::from)?;
    let repo = SourceMetaRepo::new(&transaction);
    if let Some(prior) = repo.read(RESULT_KEY)? {
        if prior != encoded {
            return Err(NativeCatalogError::CatalogResultChanged);
        }
    } else {
        repo.write(RESULT_KEY, &encoded)?;
    }
    check_active(ctx.options.cancel_token)?;
    scope.validate()?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    scope.validate()?;
    Ok(())
}

fn check_active(cancel: &AtomicBool) -> Result<(), NativeCatalogError> {
    source_kernel::source_runtime::range_view::check_active(cancel, None)?;
    Ok(())
}
