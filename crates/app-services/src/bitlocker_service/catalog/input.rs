use std::{path::Path, sync::Arc};

use domain::{structure::SourceCaptureRef, CaseId, DataSourceId};
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use evidence_core::EvidenceReader;
use import_core::bitlocker_catalog_service::{BitLockerCatalogError, BitLockerCatalogIdentity};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use volume_bitlocker::{MetadataFingerprint, VolumeIdentity};

use super::super::{
    source::{
        open_registered_plaintext, open_source_read_only, probe_plaintext_filesystem,
        BitLockerSource,
    },
    BitLockerServiceError,
};

pub(super) struct UnlockedCatalogInput {
    pub source: BitLockerSource,
    pub plaintext: Box<dyn EvidenceReader>,
    pub identity: BitLockerCatalogIdentity,
    pub fingerprint: MetadataFingerprint,
    pub identities: Vec<VolumeIdentity>,
}

pub(super) fn open(
    connection: &rusqlite::Connection,
    root: &Path,
    capture: &SourceCaptureRef,
    partition: u32,
    registry: &Arc<BitLockerUnlockRegistry>,
) -> Result<UnlockedCatalogInput, BitLockerServiceError> {
    let (current, content) = SourceRevisionRepo::new(connection)
        .current(&capture.source.case_id, &capture.source.source_id)?;
    if current != capture.source || content.acquisition_id != capture.acquisition_id {
        return Err(BitLockerCatalogError::Identity.into());
    }
    let case = CaseId(capture.source.case_id.clone());
    let source = open_source_read_only(
        connection,
        root,
        &case,
        &DataSourceId(capture.source.source_id.clone()),
        partition,
    )?;
    let (identities, registered) = super::preparation::registered_volume(&source, &case, registry)?;
    let fingerprint = registered.scope().metadata_fingerprint().clone();
    let mut plaintext = open_registered_plaintext(&source, &case, registry)?;
    let filesystem = probe_plaintext_filesystem(plaintext.as_mut())?
        .ok_or_else(|| BitLockerServiceError::UnsupportedFilesystem("unknown".into()))?;
    let identity = BitLockerCatalogIdentity {
        capture: capture.clone(),
        partition_index: partition,
        partition_offset: source.partition.offset,
        partition_length: source.partition.length,
        metadata_fingerprint: fingerprint.as_str().into(),
        filesystem,
    };
    identity.validate().map_err(|error| match error {
        BitLockerCatalogError::UnsupportedFilesystem => {
            BitLockerServiceError::UnsupportedFilesystem(identity.filesystem.clone())
        }
        error => error.into(),
    })?;
    Ok(UnlockedCatalogInput {
        source,
        plaintext,
        identity,
        fingerprint,
        identities,
    })
}
