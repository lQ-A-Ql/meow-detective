use super::super::{BitLockerRuntimeContext, BitLockerServiceError};
use super::unlock::unlock_with;
use super::{UnlockContext, UnlockMethod};
use domain::bitlocker::BitLockerVolumeStatus;
use rusqlite::Connection;
use volume_bitlocker::Passphrase;
pub fn unlock_bitlocker_with_recovery_password(
    case_conn: &Connection,
    source: &super::super::source::BitLockerSource,
    credential: Passphrase,
    runtimes: BitLockerRuntimeContext<'_>,
) -> Result<BitLockerVolumeStatus, BitLockerServiceError> {
    unlock_with(
        UnlockContext::new(case_conn, source, runtimes),
        credential,
        UnlockMethod::RecoveryPassword,
    )
}
