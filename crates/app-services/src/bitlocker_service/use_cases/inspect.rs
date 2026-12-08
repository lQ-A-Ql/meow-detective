use super::super::{
    context::BitLockerRuntimeContext,
    source::{
        open_partition_window, open_registered_plaintext, probe_plaintext_filesystem,
        BitLockerSource,
    },
    status::build_status,
    BitLockerServiceError,
};

use super::super::status::matching_identity;
use domain::bitlocker::BitLockerVolumeStatus;
use evidence_access::bitlocker_runtime::BitLockerRuntimeError;
use volume_bitlocker::{read_volume_identities, MetadataFingerprint};

pub fn inspect_bitlocker_volume(
    source: &BitLockerSource,
    runtimes: BitLockerRuntimeContext<'_>,
) -> Result<BitLockerVolumeStatus, BitLockerServiceError> {
    let case_id = &source.case_id;
    let data_source_id = &source.source.id;
    let partition_index = source.partition_index();
    let _read_lease = runtimes
        .preview_runtime
        .begin_session(case_id, data_source_id)?;
    let mut window = open_partition_window(source)?;
    let identities = read_volume_identities(&mut window)?;
    let registered = match runtimes.bitlocker_runtime.resolve_for_identities(
        &case_id.0,
        &data_source_id.0,
        partition_index as usize,
        &identities,
    ) {
        Ok(value) => Some(value),
        Err(BitLockerRuntimeError::Locked) => None,
        Err(error) => return Err(error.into()),
    };
    let (identity, stored_key_available) = status_identity(
        &identities,
        registered
            .as_ref()
            .map(|value| value.scope().metadata_fingerprint()),
        runtimes.key_store,
    )?;
    let plaintext_filesystem = if registered.is_some() {
        let mut plaintext = open_registered_plaintext(source, case_id, runtimes.bitlocker_runtime)?;
        probe_plaintext_filesystem(plaintext.as_mut())?
    } else {
        None
    };
    source.validate()?;
    Ok(build_status(
        source.binding(),
        partition_index,
        identity,
        identities.len(),
        registered.is_some(),
        stored_key_available,
        plaintext_filesystem,
    ))
}

fn status_identity<'a>(
    identities: &'a [volume_bitlocker::VolumeIdentity],
    registered: Option<&MetadataFingerprint>,
    key_store: &dyn super::super::BitLockerKeyStore,
) -> Result<(&'a volume_bitlocker::VolumeIdentity, bool), BitLockerServiceError> {
    if let Some(fingerprint) = registered {
        let identity = matching_identity(identities, fingerprint)?;
        return Ok((identity, key_store.contains(fingerprint)?));
    }
    for identity in identities {
        let fingerprint = MetadataFingerprint::from_metadata(&identity.metadata);
        if key_store.contains(&fingerprint)? {
            return Ok((identity, true));
        }
    }
    Ok((&identities[0], false))
}
