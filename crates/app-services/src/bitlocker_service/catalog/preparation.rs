use std::{path::Path, sync::Arc};

use domain::{structure::SourceCaptureRef, CaseId, DataSourceId};
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use import_core::bitlocker_catalog_service::BitLockerCatalogIdentity;
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use persistence_sqlite::CaseReadAccess;
use volume_bitlocker::read_volume_identities;

use super::super::{
    source::{open_partition_window, BitLockerSource},
    status::{build_status, matching_identity},
    BitLockerRuntimeContext, BitLockerServiceError,
};

pub struct PreparedBitLockerCatalog {
    pub identity: BitLockerCatalogIdentity,
    pub volume: domain::bitlocker::BitLockerVolumeStatus,
    pub(super) previous_receipt: Option<String>,
}

pub fn prepare_unlocked_bitlocker_catalog(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    expected: &domain::structure::SourceRevisionRef,
    partition: u32,
    runtimes: BitLockerRuntimeContext<'_>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<PreparedBitLockerCatalog, BitLockerServiceError> {
    let case = &CaseId(expected.case_id.clone());
    let source = &DataSourceId(expected.source_id.clone());
    let _lease = runtimes.preview_runtime.begin_session(case, source)?;
    let (capture, content) = SourceRevisionRepo::new(connection).current(&case.0, &source.0)?;
    if &capture != expected {
        return Err(BitLockerServiceError::EvidenceBinding(
            std::io::Error::other(source_kernel::source_runtime::SourceInvalidated),
        ));
    }
    let capture = SourceCaptureRef::new(capture, content.acquisition_id)
        .map_err(|_| BitLockerServiceError::CatalogState("source capture differs".into()))?;
    let input = super::input::open(
        connection,
        root,
        &capture,
        partition,
        runtimes.bitlocker_runtime,
    )?;
    let volume = build_status(
        input.source.binding(),
        partition,
        matching_identity(&input.identities, &input.fingerprint)?,
        input.identities.len(),
        true,
        runtimes.key_store.contains(&input.fingerprint)?,
        Some(input.identity.filesystem.clone()),
    );
    let identity = input.identity;
    let previous_receipt = import_core::bitlocker_catalog_service::published_bitlocker_catalog(
        connection, root, &identity, cancel,
    )?
    .map(|result| result.publication.batch_receipt);
    Ok(PreparedBitLockerCatalog {
        identity,
        volume,
        previous_receipt,
    })
}

pub(super) fn registered_volume(
    source: &BitLockerSource,
    case: &CaseId,
    registry: &Arc<BitLockerUnlockRegistry>,
) -> Result<
    (
        Vec<volume_bitlocker::VolumeIdentity>,
        evidence_access::bitlocker_runtime::RegisteredBitLockerVolume,
    ),
    BitLockerServiceError,
> {
    let identities = read_volume_identities(&mut open_partition_window(source)?)?;
    let registered = registry.resolve_for_identities(
        &case.0,
        &source.source.id.0,
        source.partition.partition_index as usize,
        &identities,
    )?;
    Ok((identities, registered))
}

pub(super) fn validate_registered_input(
    source: &BitLockerSource,
    identity: &BitLockerCatalogIdentity,
    registry: &Arc<BitLockerUnlockRegistry>,
) -> Result<(), BitLockerServiceError> {
    let case = CaseId(identity.capture.source.case_id.clone());
    let (_, registered) = registered_volume(source, &case, registry)?;
    if source.partition.offset != identity.partition_offset
        || source.partition.length != identity.partition_length
        || registered.scope().metadata_fingerprint().as_str() != identity.metadata_fingerprint
    {
        return Err(BitLockerServiceError::CatalogUpdate(
            import_core::bitlocker_catalog_service::BitLockerCatalogError::Identity,
        ));
    }
    Ok(())
}
