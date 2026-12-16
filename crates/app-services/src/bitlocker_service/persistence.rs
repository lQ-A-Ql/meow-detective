use domain::bitlocker::BitLockerVolumeStatus;
use domain::{CaseId, DataSourceId};
use persistence_sqlite::repositories::bitlocker_restore_intent_repo::{
    BitLockerRestoreIntentRepo, BitLockerRestoreStatus,
};
use persistence_sqlite::{CaseWriteAccess, CaseWriteSession};
use volume_bitlocker::{
    read_volume_identities, restore_volume_from_persisted_key, MetadataFingerprint, VerifiedUnlock,
    VolumeIdentity,
};

use super::{
    activation::activate_verified,
    audit::{self, BitLockerAudit},
    inspect_bitlocker_volume,
    source::{open_partition_window, BitLockerSource},
    status::build_status,
    BitLockerRuntimeContext, BitLockerServiceError,
};

pub fn restore_persisted_bitlocker_key(
    case_conn: &mut CaseWriteSession,
    source: &BitLockerSource,
    runtimes: BitLockerRuntimeContext<'_>,
) -> Result<BitLockerVolumeStatus, BitLockerServiceError> {
    source.scope.with_case_fence(case_conn, |case_conn| {
        let status =
            restore_persisted_bitlocker_key_for_fingerprint(case_conn, source, None, runtimes)?;
        source.validate()?;
        let data_source_id = &source.source.id;
        let partition_index = source.partition_index();
        case_conn.with_immediate_tx(|tx| {
            let repo = BitLockerRestoreIntentRepo::new(tx);
            repo.upsert_enabled(
                data_source_id,
                partition_index,
                &status.metadata_fingerprint,
            )?;
            repo.mark_status(
                data_source_id,
                partition_index,
                BitLockerRestoreStatus::Restored,
                None,
            )?;
            Ok::<(), BitLockerServiceError>(())
        })?;
        Ok(status)
    })
}

pub(crate) fn restore_persisted_bitlocker_key_for_fingerprint(
    case_conn: &(impl CaseWriteAccess + ?Sized),
    source: &BitLockerSource,
    expected_fingerprint: Option<&str>,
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
    let (identity, fingerprint, verified) =
        load_verified_unlock(&identities, expected_fingerprint, runtimes.key_store).inspect_err(
            |error| {
                audit_persistence(
                    case_conn,
                    case_id,
                    data_source_id,
                    partition_index,
                    identities.first(),
                    "restoreKey",
                    "failed",
                    error_code(error),
                );
            },
        )?;
    let activated = activate_verified(
        source,
        case_id,
        partition_index,
        runtimes.preview_runtime,
        runtimes.bitlocker_runtime,
        verified,
    )
    .inspect_err(|_error| {
        audit_persistence(
            case_conn,
            case_id,
            data_source_id,
            partition_index,
            Some(&identity),
            "restoreKey",
            "failed",
            Some("BITLOCKER_PLAINTEXT_PROBE_FAILED"),
        );
    })?;
    audit_persistence(
        case_conn,
        case_id,
        data_source_id,
        partition_index,
        Some(&activated.identity),
        "restoreKey",
        "success",
        None,
    );
    debug_assert_eq!(fingerprint, activated.fingerprint);
    source.validate()?;
    Ok(build_status(
        source.binding(),
        partition_index,
        &activated.identity,
        identities.len(),
        true,
        true,
        activated.plaintext_filesystem,
    ))
}

pub fn forget_persisted_bitlocker_key(
    case_conn: &mut CaseWriteSession,
    source: &BitLockerSource,
    runtimes: BitLockerRuntimeContext<'_>,
) -> Result<BitLockerVolumeStatus, BitLockerServiceError> {
    source.scope.with_case_fence(case_conn, |case_conn| {
        forget_persisted_key(case_conn, source, runtimes)
    })
}

fn forget_persisted_key(
    case_conn: &(impl CaseWriteAccess + ?Sized),
    source: &BitLockerSource,
    runtimes: BitLockerRuntimeContext<'_>,
) -> Result<BitLockerVolumeStatus, BitLockerServiceError> {
    let case_id = &source.case_id;
    let data_source_id = &source.source.id;
    let partition_index = source.partition_index();
    source.validate()?;
    let identity = {
        let _read_lease = runtimes
            .preview_runtime
            .begin_session(case_id, data_source_id)?;
        let mut window = open_partition_window(source)?;
        let identities = read_volume_identities(&mut window)?;
        for candidate in &identities {
            let fingerprint = MetadataFingerprint::from_metadata(&candidate.metadata);
            runtimes.key_store.delete(&fingerprint)?;
        }
        identities[0].clone()
    };
    BitLockerRestoreIntentRepo::new(case_conn).remove(data_source_id, partition_index)?;
    audit_persistence(
        case_conn,
        case_id,
        data_source_id,
        partition_index,
        Some(&identity),
        "forgetKey",
        "success",
        None,
    );
    inspect_bitlocker_volume(source, runtimes)
}

fn load_verified_unlock(
    identities: &[VolumeIdentity],
    expected_fingerprint: Option<&str>,
    key_store: &dyn super::BitLockerKeyStore,
) -> Result<(VolumeIdentity, MetadataFingerprint, VerifiedUnlock), BitLockerServiceError> {
    if let Some(expected_fingerprint) = expected_fingerprint {
        let identity = identities
            .iter()
            .find(|identity| {
                MetadataFingerprint::from_metadata(&identity.metadata).as_str()
                    == expected_fingerprint
            })
            .ok_or(BitLockerServiceError::PersistedKeyFingerprintMismatch)?;
        let fingerprint = MetadataFingerprint::from_metadata(&identity.metadata);
        let blob = key_store
            .load(&fingerprint)?
            .ok_or(BitLockerServiceError::StoredKeyNotFound)?;
        let verified = restore_volume_from_persisted_key(identity.clone(), blob)?;
        return Ok((identity.clone(), fingerprint, verified));
    }
    for identity in identities {
        let fingerprint = MetadataFingerprint::from_metadata(&identity.metadata);
        if let Some(blob) = key_store.load(&fingerprint)? {
            let verified = restore_volume_from_persisted_key(identity.clone(), blob)?;
            return Ok((identity.clone(), fingerprint, verified));
        }
    }
    Err(BitLockerServiceError::StoredKeyNotFound)
}

#[allow(clippy::too_many_arguments)]
fn audit_persistence(
    case_conn: &(impl CaseWriteAccess + ?Sized),
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    partition_index: u32,
    identity: Option<&VolumeIdentity>,
    operation: &str,
    outcome: &str,
    error_code: Option<&str>,
) {
    let fingerprint = identity.map(|value| MetadataFingerprint::from_metadata(&value.metadata));
    audit::record(
        case_conn,
        BitLockerAudit {
            case_id: &case_id.0,
            data_source_id: &data_source_id.0,
            partition_index,
            metadata_fingerprint: fingerprint.as_ref().map(MetadataFingerprint::as_str),
            operation,
            outcome,
            error_code,
            extra_details: None,
        },
    );
}

fn error_code(error: &BitLockerServiceError) -> Option<&'static str> {
    use domain::error::ServiceErrorCategory;
    error.code()
}
