use super::super::{
    activation::activate_verified, source::BitLockerSource, status::build_status,
    BitLockerServiceError,
};
use super::unlock_audit::audit_unlock;
use super::{UnlockContext, UnlockMethod};
use domain::bitlocker::{BitLockerVolumeStatus, RecoveryPasswordReconstruction};
use persistence_sqlite::repositories::bitlocker_restore_intent_repo::BitLockerRestoreIntentRepo;
use persistence_sqlite::CaseWriteAccess;
use volume_bitlocker::{MetadataFingerprint, VerifiedUnlock};
#[allow(clippy::too_many_arguments)]
pub(in crate::bitlocker_service) fn complete_verified_unlock(
    context: &UnlockContext<'_>,
    case_conn: &(impl CaseWriteAccess + ?Sized),
    source: &BitLockerSource,
    identities: &[volume_bitlocker::VolumeIdentity],
    verified: VerifiedUnlock,
    method: UnlockMethod,
    recovery_reveal: Option<RecoveryPasswordReconstruction>,
) -> Result<BitLockerVolumeStatus, BitLockerServiceError> {
    source.validate()?;
    let fingerprint = MetadataFingerprint::from_metadata(&verified.identity().metadata);
    let persisted_blob = verified.persisted_key_blob();
    let activated = match activate_verified(
        source,
        context.case_id,
        context.partition_index,
        context.runtimes.preview_runtime,
        context.runtimes.bitlocker_runtime,
        verified,
    ) {
        Ok(value) => value,
        Err(error) => {
            audit_unlock(
                case_conn,
                context,
                fingerprint.as_str(),
                method,
                "failed",
                Some("BITLOCKER_PLAINTEXT_PROBE_FAILED"),
            );
            return Err(error);
        }
    };
    if let Err(error) = context
        .runtimes
        .key_store
        .store(&activated.fingerprint, persisted_blob)
    {
        context.runtimes.bitlocker_runtime.invalidate_partition(
            &context.case_id.0,
            &context.data_source_id.0,
            context.partition_index as usize,
        )?;
        audit_unlock(
            case_conn,
            context,
            activated.fingerprint.as_str(),
            method,
            "failed",
            Some("BITLOCKER_KEY_STORE_FAILED"),
        );
        return Err(error.into());
    }
    if let Err(error) = BitLockerRestoreIntentRepo::new(case_conn).upsert_enabled(
        context.data_source_id,
        context.partition_index,
        activated.fingerprint.as_str(),
    ) {
        let _ = context.runtimes.key_store.delete(&activated.fingerprint);
        context.runtimes.bitlocker_runtime.invalidate_partition(
            &context.case_id.0,
            &context.data_source_id.0,
            context.partition_index as usize,
        )?;
        audit_unlock(
            case_conn,
            context,
            activated.fingerprint.as_str(),
            method,
            "failed",
            Some("BITLOCKER_RESTORE_INTENT_STORE_FAILED"),
        );
        return Err(error.into());
    }
    audit_unlock(
        case_conn,
        context,
        activated.fingerprint.as_str(),
        method,
        "success",
        None,
    );
    let mut status = build_status(
        source.binding(),
        context.partition_index,
        &activated.identity,
        identities.len(),
        true,
        true,
        activated.plaintext_filesystem,
    );
    status.recovery_password_reconstruction = recovery_reveal;
    source.validate()?;
    Ok(status)
}
