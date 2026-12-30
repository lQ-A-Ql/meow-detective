use std::{path::Path, sync::atomic::AtomicBool};

use domain::{structure::SourceCaptureRef, DataSourceId, JobId};
use persistence_source::repositories::SourceMetaRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageOperationState;
use persistence_sqlite::repositories::{
    SourceCatalogHandoff, StorageControlRepo, StructureLifecycleRepo,
};
use source_kernel::source_runtime::SourceReadScope;

use crate::import_pipeline::context::ImportJobContext;

use super::{
    CatalogBuildResult, CatalogContent, CatalogCounts, CatalogHandoff, CatalogPublication,
    NativeCatalogError,
};

const RESULT_KEY: &str = "native-catalog:publication-result:v1";
const MAX_RESULT_BYTES: usize = 256 * 1024;

pub fn published_catalog_result(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    capture: &SourceCaptureRef,
    cancel: &AtomicBool,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    check_active(cancel)?;
    let control = persistence_source::control::open_registered_source_db_read_only(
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
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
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
        || domain::DataSourcePlatform::from_storage_str(Some(&storage.platform))? != result.platform
    {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    let native = persistence_source::runtime::open_source_read_only(case_root, &id.0)?
        .catalog_handle(&id.0)?;
    let manifest = native.verified_catalog_manifest(&id.0, cancel)?;
    let control = persistence_source::control::open_registered_source_db_read_only(
        connection, case_root, &id,
    )?;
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
        persistence_source::store::BatchReceiptState::Present { .. }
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
    ctx: &mut ImportJobContext<'_>,
    result: &CatalogBuildResult,
) -> Result<(), NativeCatalogError> {
    let case_root = ctx.case_root;
    let cancel = ctx.options.cancel_token;
    save_result(case_root, ctx.source_connection_mut()?, result, cancel)
}

fn save_result(
    case_root: &Path,
    control: &mut persistence_source::SourceWriteSession,
    result: &CatalogBuildResult,
    cancel: &AtomicBool,
) -> Result<(), NativeCatalogError> {
    let encoded = serde_json::to_string(result)?;
    if encoded.len() > MAX_RESULT_BYTES {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    let scope = SourceReadScope::acquire(case_root, &result.capture.source)?;
    scope.with_source_fence(control, |control| {
        control.with_deferred_tx(|transaction| {
            let repo = SourceMetaRepo::new(transaction);
            if let Some(prior) = repo.read(RESULT_KEY)? {
                if prior != encoded {
                    return Err(NativeCatalogError::CatalogResultChanged);
                }
            } else {
                repo.write(RESULT_KEY, &encoded)?;
            }
            check_active(cancel)?;
            scope.validate_full()?;
            Ok(())
        })
    })?;
    scope.validate_full()?;
    Ok(())
}

/// Re-enter the publishing attempt for this source only. A prepared handoff
/// belongs to the job that produced it, unlike a fully published catalog.
pub fn resume_catalog_publication(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_root: &Path,
    capture: &SourceCaptureRef,
    job: &JobId,
    cancel: &AtomicBool,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    check_active(cancel)?;
    let source = &capture.source;
    let id = DataSourceId(source.source_id.clone());
    if let Some(stored) = StructureLifecycleRepo::new(connection)
        .source_catalog_handoff(&source.case_id, &source.source_id)?
        .filter(|handoff| handoff.status == "prepared")
    {
        if stored.attempt_id != job.0
            || stored.operation_id != crate::import_pipeline::source_import_operation_id(&id, job)
        {
            return Err(NativeCatalogError::CatalogResultChanged);
        }
        return recover_catalog_handoff(
            connection,
            case_root,
            &stored,
            &source.case_id,
            Some(capture),
            cancel,
        )?
        .ok_or(NativeCatalogError::CatalogResultUnavailable);
    }
    published_catalog_result(connection, case_root, capture, cancel)
}

pub fn recover_catalog_handoffs(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
    cancel: &AtomicBool,
) -> Result<u32, NativeCatalogError> {
    let handoffs = StructureLifecycleRepo::new(connection)
        .list_prepared_source_catalog_handoffs(case_id, 128)?;
    let mut recovered = 0;
    for stored in handoffs {
        if recover_catalog_handoff(connection, case_root, &stored, case_id, None, cancel)?.is_some()
        {
            recovered += 1;
        }
    }
    Ok(recovered)
}

fn recover_catalog_handoff(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_root: &Path,
    stored: &SourceCatalogHandoff,
    case_id: &str,
    expected: Option<&SourceCaptureRef>,
    cancel: &AtomicBool,
) -> Result<Option<CatalogBuildResult>, NativeCatalogError> {
    check_active(cancel)?;
    let handoff = decode_catalog_handoff(stored, case_id)?;
    let id = DataSourceId(handoff.source_id.clone());
    let storage = DataSourceRepo::new(connection)
        .find_storage(&id)?
        .ok_or(NativeCatalogError::CatalogResultUnavailable)?;
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Ok(None);
    }
    let (reference, content) = SourceRevisionRepo::new(connection).current(case_id, &id.0)?;
    if content.acquisition_id.as_str() != handoff.acquisition_id.as_str() {
        return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
    }
    let capture = SourceCaptureRef::new(reference.clone(), content.acquisition_id)
        .map_err(|_| NativeCatalogError::SourceIdentity)?;
    if expected.is_some_and(|capture_ref| *capture_ref != capture) {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    let native = persistence_source::runtime::open_source_read_only(case_root, &id.0)?;
    let manifest = native.verified_catalog_manifest(&id.0, cancel)?;
    let operation = StorageControlRepo::new(connection)
        .find_operation(&handoff.operation_id)?
        .ok_or(NativeCatalogError::CatalogResultUnavailable)?;
    if operation.state != StorageOperationState::Published
        || operation.case_id != case_id
        || operation.source_id.as_deref() != Some(id.0.as_str())
        || operation.attempt_id != handoff.attempt_id
        || handoff.operation_id
            != crate::import_pipeline::source_import_operation_id(
                &id,
                &JobId(handoff.attempt_id.clone()),
            )
        || manifest.source_id != id.0
        || operation.expected_batch_digest.as_deref() != Some(handoff.batch_receipt.as_str())
        || manifest.projection_batch_digest != handoff.batch_receipt
        || manifest.attempt_id != handoff.attempt_id
    {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    let namespace = (handoff.content == CatalogContent::Filesystem)
        .then(|| super::published_namespace_locator(case_root, &reference, 512, 1024 * 1024))
        .transpose()?;
    let result = CatalogBuildResult {
        capture,
        platform: domain::DataSourcePlatform::from_storage_str(Some(&storage.platform))?,
        content: handoff.content,
        counts: CatalogCounts {
            files: handoff.counts.files,
            directories: handoff.counts.directories,
            total_bytes: handoff.counts.total_bytes,
            warnings: handoff.counts.warnings,
            skipped: handoff.counts.skipped,
            failed: handoff.counts.failed,
            incomplete_diagnostics: handoff.counts.incomplete_diagnostics,
        },
        publication: CatalogPublication {
            operation_id: handoff.operation_id,
            attempt_id: handoff.attempt_id,
            generation: native
                .source_root()
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or(NativeCatalogError::SourceIdentity)?
                .to_string(),
            manifest,
            batch_receipt: handoff.batch_receipt,
        },
        namespace,
        diagnostics: handoff.diagnostics,
    };
    let mut source = source_kernel::source_db::open_reconstruction_source_for_write_by_id(
        connection,
        case_root,
        &domain::CaseId(case_id.into()),
        &id,
    )
    .map_err(source_kernel::source_db::ReadySourceError::into_db_error)?;
    save_result(case_root, &mut source.connection, &result, cancel)?;
    validate_published_catalog_result(&result, connection, case_root, cancel)?;
    StructureLifecycleRepo::new(connection).mark_source_catalog_handoff_published(
        &id.0,
        &result.publication.operation_id,
        &result.publication.attempt_id,
    )?;
    Ok(Some(result))
}

fn decode_catalog_handoff(
    stored: &SourceCatalogHandoff,
    case_id: &str,
) -> Result<CatalogHandoff, NativeCatalogError> {
    if stored.case_id != case_id {
        return Err(NativeCatalogError::SourceIdentity);
    }
    if blake3::hash(stored.handoff_json.as_bytes())
        .to_hex()
        .as_str()
        != stored.handoff_blake3
    {
        return Err(NativeCatalogError::CatalogResultChanged);
    }
    let handoff: CatalogHandoff = serde_json::from_str(&stored.handoff_json)?;
    if handoff.case_id != case_id
        || handoff.source_id != stored.data_source_id
        || handoff.operation_id != stored.operation_id
        || handoff.attempt_id != stored.attempt_id
    {
        return Err(NativeCatalogError::SourceIdentity);
    }
    Ok(handoff)
}

fn check_active(cancel: &AtomicBool) -> Result<(), NativeCatalogError> {
    source_kernel::source_runtime::check_active(cancel, None)?;
    Ok(())
}
