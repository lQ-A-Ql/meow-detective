use super::{BitLockerRuntimeContext, BitLockerServiceError};

pub enum VolumeOperation {
    Inspect,
    Lock,
    Restore,
    Forget,
}

pub fn execute_volume_operation(
    operation: VolumeOperation,
    connection: &rusqlite::Connection,
    source: &super::BitLockerSource,
    context: BitLockerRuntimeContext<'_>,
) -> Result<domain::bitlocker::BitLockerVolumeStatus, BitLockerServiceError> {
    match operation {
        VolumeOperation::Inspect => super::inspect_bitlocker_volume(source, context),
        VolumeOperation::Lock => super::lock_bitlocker_volume(connection, source, context),
        VolumeOperation::Restore => {
            super::restore_persisted_bitlocker_key(connection, source, context)
        }
        VolumeOperation::Forget => {
            super::forget_persisted_bitlocker_key(connection, source, context)
        }
    }
}
