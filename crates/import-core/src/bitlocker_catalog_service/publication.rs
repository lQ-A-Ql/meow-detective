use domain::{structure::SourceCaptureRef, DataSourceId};
use persistence_source::{
    repositories::source_meta_repo::SourceMetaRepo,
    runtime::ReadOnlySourceStorageHandle,
    store::meta,
    store::{PersistMode, SourceGenerationManifest},
    SourceReadAccess, SourceWriteAccess,
};
use persistence_sqlite::{CaseReadAccess, CaseWriteSession, CaseWriteTx};
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::SourcePublicationLease;
use std::{path::Path, sync::atomic::AtomicBool};

use super::{
    result::CatalogRecord, BitLockerCatalogError, BitLockerCatalogIdentity,
    BitLockerCatalogPublication, BitLockerCatalogResult,
};

const CURRENT: &str = "bitlocker-catalog:current-publication:v1";
const MAX_RECORD_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredPublication {
    record: CatalogRecord,
    manifest: SourceGenerationManifest,
    batch_receipt: String,
}

pub(super) fn seal(
    connection: &(impl SourceWriteAccess + ?Sized),
    record: &CatalogRecord,
    cancel: &AtomicBool,
) -> Result<String, BitLockerCatalogError> {
    super::active(cancel, None)?;
    let store = persistence_source::runtime::require_source_store_for_write(connection)?;
    let adapter_hint = record.identity.adapter_hint()?;
    let digest = meta::write_bitlocker_catalog_marker(
        &store,
        &adapter_hint,
        &record.identity.capture.source.source_id,
        record.identity.capture.source.revision,
        record,
    )?;
    persistence_source::store::seal_source_generation_with_control(
        &store,
        &record.identity.capture.source.source_id,
        &record.attempt_id,
        &digest,
        cancel,
        |_, _| {},
    )?;
    store.database().persist(PersistMode::SyncAll)?;
    persistence_source::store::pin_verified_immutable_catalog(
        &store,
        &record.identity.capture.source.source_id,
        cancel,
    )?;
    Ok(digest)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn publish(
    case: &mut CaseWriteSession,
    root: &Path,
    build: &(impl SourceWriteAccess + ?Sized),
    record: &CatalogRecord,
    digest: &str,
    parent: &persistence_source::store::SourceReadHandle,
    parent_sequence: u64,
    lease: &SourcePublicationLease,
    cancel: &AtomicBool,
    validate: &dyn Fn(&CaseWriteTx<'_>) -> Result<(), BitLockerCatalogError>,
) -> Result<BitLockerCatalogResult, BitLockerCatalogError> {
    let id = DataSourceId(record.identity.capture.source.source_id.clone());
    let store = persistence_source::runtime::require_source_store_for_write(build)?;
    let manifest =
        persistence_source::store::pin_verified_immutable_catalog(&store, &id.0, cancel)?;
    let stored = StoredPublication {
        record: record.clone(),
        manifest,
        batch_receipt: digest.into(),
    };
    let encoded = serde_json::to_string(&stored)?;
    if encoded.len() > MAX_RECORD_BYTES {
        return Err(BitLockerCatalogError::Publication);
    }
    let mut control = persistence_source::control::open_registered_source_db(case, root, &id)?;
    let native_fence = lease.with_case_fence(case, |case| {
        lease.with_source_fence(&mut control, |control| {
            case.with_immediate_tx(|transaction| {
                super::active(cancel, None)?;
                validate(transaction)?;
                super::require_capture(transaction, &record.identity.capture)?;
                let storage =
                    persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(
                        transaction,
                    )
                    .find_storage(&id)?
                    .ok_or(BitLockerCatalogError::Identity)?;
                if storage.platform != record.platform {
                    return Err(BitLockerCatalogError::GenerationChanged);
                }
                lease.validate()?;
                control.with_immediate_tx(|source_transaction| {
                    let native_fence = parent.catalog_update_fence(parent_sequence).map_err(
                        |error| match error {
                            persistence_source::store::StorageError::WriteConflict
                            | persistence_source::store::StorageError::WriteSessionBusy => {
                                BitLockerCatalogError::GenerationChanged
                            }
                            error => BitLockerCatalogError::Generation(error),
                        },
                    )?;
                    persistence_source::control::generation::bind_generation_if_current(
                        source_transaction,
                        &record.parent_generation,
                        &record.generation,
                    )?;
                    SourceMetaRepo::new(source_transaction).write(CURRENT, &encoded)?;
                    SourceMetaRepo::new(source_transaction)
                        .write(&partition_key(&record.identity)?, &encoded)?;
                    super::active(cancel, None)?;
                    validate(transaction)?;
                    lease.validate()?;
                    // Hold the catalog fence through the source commit and the enclosing case commit.
                    Ok::<_, BitLockerCatalogError>(native_fence)
                })
            })
        })
    })?;
    drop(native_fence);
    let result = result_from_stored(root, stored)?;
    validate_bitlocker_catalog(&result, case, root, cancel)?;
    Ok(result)
}

pub fn published_bitlocker_catalog(
    case: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    identity: &BitLockerCatalogIdentity,
    cancel: &AtomicBool,
) -> Result<Option<BitLockerCatalogResult>, BitLockerCatalogError> {
    let result = read_publication(
        case,
        root,
        &identity.capture,
        &partition_key(identity)?,
        cancel,
    )?;
    if result
        .as_ref()
        .is_some_and(|result| result.identity != *identity)
    {
        return Err(BitLockerCatalogError::Identity);
    }
    Ok(result)
}

pub fn current_bitlocker_catalog(
    case: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    capture: &SourceCaptureRef,
    cancel: &AtomicBool,
) -> Result<Option<BitLockerCatalogResult>, BitLockerCatalogError> {
    read_publication(case, root, capture, CURRENT, cancel)
}

fn read_publication(
    case: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    capture: &SourceCaptureRef,
    key: &str,
    cancel: &AtomicBool,
) -> Result<Option<BitLockerCatalogResult>, BitLockerCatalogError> {
    super::active(cancel, None)?;
    super::require_capture(case, capture)?;
    let control = persistence_source::control::open_registered_source_db_read_only(
        case,
        root,
        &DataSourceId(capture.source.source_id.clone()),
    )?;
    let Some(encoded) = SourceMetaRepo::new(&control).read(key)? else {
        return Ok(None);
    };
    if encoded.len() > MAX_RECORD_BYTES {
        return Err(BitLockerCatalogError::Publication);
    }
    let stored: StoredPublication = serde_json::from_str(&encoded)?;
    if stored.record.identity.capture != *capture {
        return Err(BitLockerCatalogError::Identity);
    }
    let result = result_from_stored(root, stored)?;
    validate_bitlocker_catalog(&result, case, root, cancel)?;
    Ok(Some(result))
}

pub fn validate_bitlocker_catalog(
    result: &BitLockerCatalogResult,
    case: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    cancel: &AtomicBool,
) -> Result<(), BitLockerCatalogError> {
    super::active(cancel, None)?;
    result.identity.validate()?;
    let capture = &result.identity.capture;
    super::require_capture(case, capture)?;
    let storage = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(case)
        .find_storage(&DataSourceId(capture.source.source_id.clone()))?
        .ok_or(BitLockerCatalogError::Identity)?;
    if storage.platform != result.platform {
        return Err(BitLockerCatalogError::Identity);
    }
    let native =
        persistence_source::runtime::open_source_read_only(root, &capture.source.source_id)?
            .catalog_handle(&capture.source.source_id)?;
    let manifest = native.verified_catalog_manifest(&capture.source.source_id, cancel)?;
    if manifest != result.namespace_manifest
        || manifest.source_id != capture.source.source_id
        || result.namespace.source != capture.source
    {
        return Err(BitLockerCatalogError::Publication);
    }
    let record = CatalogRecord::from_result(result);
    validate_record(&native, &record, &result.publication.batch_receipt)?;
    let control = persistence_source::control::open_registered_source_db_read_only(
        case,
        root,
        &DataSourceId(capture.source.source_id.clone()),
    )?;
    let encoded = SourceMetaRepo::new(&control)
        .read(&partition_key(&result.identity)?)?
        .ok_or(BitLockerCatalogError::Publication)?;
    validate_original_publication(root, &control, result, cancel)?;
    let expected = StoredPublication {
        record,
        manifest: result.publication.manifest.clone(),
        batch_receipt: result.publication.batch_receipt.clone(),
    };
    if encoded.len() > MAX_RECORD_BYTES
        || serde_json::from_str::<StoredPublication>(&encoded)? != expected
    {
        return Err(BitLockerCatalogError::Publication);
    }
    result
        .namespace
        .open(root)
        .map_err(|error| BitLockerCatalogError::Io(std::io::Error::other(error)))?
        .validate_current()?;
    super::active(cancel, None)
}

fn validate_record(
    native: &ReadOnlySourceStorageHandle,
    record: &CatalogRecord,
    digest: &str,
) -> Result<(), BitLockerCatalogError> {
    let adapter_hint = record.identity.adapter_hint()?;
    if !meta::verify_bitlocker_catalog_marker(
        native,
        &adapter_hint,
        &record.identity.capture.source.source_id,
        record.identity.capture.source.revision,
        record,
        digest,
    )? {
        return Err(BitLockerCatalogError::Publication);
    }
    Ok(())
}

fn result_from_stored(
    root: &Path,
    stored: StoredPublication,
) -> Result<BitLockerCatalogResult, BitLockerCatalogError> {
    let record = stored.record;
    let namespace = crate::native_catalog_service::published_namespace_locator(
        root,
        &record.identity.capture.source,
        512,
        1024 * 1024,
    )
    .map_err(|error| BitLockerCatalogError::Io(std::io::Error::other(error)))?;
    let namespace_manifest = persistence_source::runtime::open_source_read_only(
        root,
        &record.identity.capture.source.source_id,
    )?
    .catalog_handle(&record.identity.capture.source.source_id)?
    .generation_manifest(&record.identity.capture.source.source_id)?;
    Ok(BitLockerCatalogResult {
        identity: record.identity,
        platform: record.platform,
        counts: record.counts,
        warnings: record.warnings,
        publication: BitLockerCatalogPublication {
            generation: record.generation,
            parent_generation: record.parent_generation,
            parent_manifest: record.parent_manifest,
            manifest: stored.manifest,
            batch_receipt: stored.batch_receipt,
            work_key: record.work_key,
        },
        namespace_manifest,
        namespace,
    })
}

fn partition_key(identity: &BitLockerCatalogIdentity) -> Result<String, BitLockerCatalogError> {
    Ok(format!(
        "bitlocker-catalog:publication:{}",
        identity.adapter_hint()?
    ))
}

fn validate_original_publication(
    root: &Path,
    control: &(impl SourceReadAccess + ?Sized),
    result: &BitLockerCatalogResult,
    cancel: &AtomicBool,
) -> Result<(), BitLockerCatalogError> {
    let id = &result.identity.capture.source.source_id;
    let generation = &result.publication.generation;
    if generation
        != &format!(
            "source.fjall.build.{}",
            result.publication.manifest.attempt_id
        )
    {
        return Err(BitLockerCatalogError::Publication);
    }
    let database = control
        .database_path()
        .ok_or(BitLockerCatalogError::Publication)?;
    let directory = database
        .parent()
        .ok_or(BitLockerCatalogError::Publication)?;
    let path =
        persistence_source::control::safe_existing_case_path(root, &directory.join(generation))?;
    let original = persistence_source::runtime::ReadOnlyStorageRuntime::open(path)?.source();
    if original.verified_catalog_manifest(id, cancel)? != result.publication.manifest
        || result.publication.manifest.projection_batch_digest != result.publication.batch_receipt
    {
        return Err(BitLockerCatalogError::Publication);
    }
    validate_record(
        &original,
        &CatalogRecord::from_result(result),
        &result.publication.batch_receipt,
    )
}
