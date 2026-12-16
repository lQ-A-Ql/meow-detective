use super::super::{
    audit::{self, BitLockerAudit},
    source::open_partition_window,
    BitLockerRuntimeContext, BitLockerServiceError,
};
use super::{complete_verified_unlock, UnlockContext, UnlockMethod};
use domain::bitlocker::BitLockerVolumeStatus;
use persistence_sqlite::{CaseWriteAccess, CaseWriteSession};
use volume_bitlocker::{read_volume_identities, MetadataFingerprint, Passphrase};

pub(in crate::bitlocker_service) fn unlock_with(
    case_conn: &(impl CaseWriteAccess + ?Sized),
    context: UnlockContext<'_>,
    credential: Passphrase,
    method: UnlockMethod,
) -> Result<BitLockerVolumeStatus, BitLockerServiceError> {
    let _read_lease = context
        .runtimes
        .preview_runtime
        .begin_session(context.case_id, context.data_source_id)?;
    let source = context.source;
    source.validate()?;
    let mut window = open_partition_window(source)?;
    let identities = read_volume_identities(&mut window)?;
    let fingerprint = MetadataFingerprint::from_metadata(&identities[0].metadata);
    let verified = match method.apply(&mut window, &credential) {
        Ok(value) => value,
        Err(error) => {
            audit_unlock(
                case_conn,
                &context,
                fingerprint.as_str(),
                method,
                "failed",
                Some(error.code()),
            );
            return Err(error.into());
        }
    };
    complete_verified_unlock(
        &context,
        case_conn,
        source,
        &identities,
        verified,
        method,
        None,
    )
}

pub fn unlock_bitlocker_with_password(
    case_conn: &mut CaseWriteSession,
    source: &super::super::source::BitLockerSource,
    credential: Passphrase,
    runtimes: BitLockerRuntimeContext<'_>,
) -> Result<BitLockerVolumeStatus, BitLockerServiceError> {
    source.scope.with_case_fence(case_conn, |case_conn| {
        unlock_with(
            case_conn,
            UnlockContext::new(source, runtimes),
            credential,
            UnlockMethod::Password,
        )
    })
}

pub fn unlock_bitlocker_with_recovery_password(
    case_conn: &mut CaseWriteSession,
    source: &super::super::source::BitLockerSource,
    credential: Passphrase,
    runtimes: BitLockerRuntimeContext<'_>,
) -> Result<BitLockerVolumeStatus, BitLockerServiceError> {
    source.scope.with_case_fence(case_conn, |case_conn| {
        unlock_with(
            case_conn,
            UnlockContext::new(source, runtimes),
            credential,
            UnlockMethod::RecoveryPassword,
        )
    })
}

pub(in crate::bitlocker_service) fn audit_unlock(
    case_conn: &(impl CaseWriteAccess + ?Sized),
    context: &UnlockContext<'_>,
    metadata_fingerprint: &str,
    method: UnlockMethod,
    outcome: &str,
    error_code: Option<&str>,
) {
    audit::record(
        case_conn,
        BitLockerAudit {
            case_id: &context.case_id.0,
            data_source_id: &context.data_source_id.0,
            partition_index: context.partition_index,
            metadata_fingerprint: Some(metadata_fingerprint),
            operation: method.audit_name(),
            outcome,
            error_code,
            extra_details: None,
        },
    );
}
