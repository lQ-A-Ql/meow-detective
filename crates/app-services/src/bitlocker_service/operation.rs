use persistence_sqlite::{CaseReadAccess, CaseWriteSession};

use super::{BitLockerRuntimeContext, BitLockerServiceError};

pub enum VolumeOperation {
    Inspect,
    Lock,
    Restore,
    Forget,
}

pub fn execute_volume_read_operation(
    operation: VolumeOperation,
    _connection: &(impl CaseReadAccess + ?Sized),
    source: &super::BitLockerSource,
    context: BitLockerRuntimeContext<'_>,
) -> Result<domain::bitlocker::BitLockerVolumeStatus, BitLockerServiceError> {
    match operation {
        VolumeOperation::Inspect => super::inspect_bitlocker_volume(source, context),
        VolumeOperation::Lock | VolumeOperation::Restore | VolumeOperation::Forget => {
            Err(BitLockerServiceError::InvalidOperation)
        }
    }
}

pub fn execute_volume_write_operation(
    operation: VolumeOperation,
    connection: &mut CaseWriteSession,
    source: &super::BitLockerSource,
    context: BitLockerRuntimeContext<'_>,
) -> Result<domain::bitlocker::BitLockerVolumeStatus, BitLockerServiceError> {
    match operation {
        VolumeOperation::Lock => super::lock_bitlocker_volume(connection, source, context),
        VolumeOperation::Restore => {
            super::restore_persisted_bitlocker_key(connection, source, context)
        }
        VolumeOperation::Forget => {
            super::forget_persisted_bitlocker_key(connection, source, context)
        }
        VolumeOperation::Inspect => Err(BitLockerServiceError::InvalidOperation),
    }
}
