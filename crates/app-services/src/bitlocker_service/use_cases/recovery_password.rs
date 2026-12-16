use super::super::{BitLockerRuntimeContext, BitLockerServiceError};
use super::unlock::unlock_with;
use super::{UnlockContext, UnlockMethod};
use domain::bitlocker::BitLockerVolumeStatus;
use persistence_sqlite::CaseWriteSession;
use volume_bitlocker::Passphrase;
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
