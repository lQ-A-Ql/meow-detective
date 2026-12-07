use super::super::BitLockerRuntimeContext;
use domain::{CaseId, DataSourceId};
use rusqlite::Connection;
use volume_bitlocker::{
    unlock_volume_with_password as unlock_password,
    unlock_volume_with_recovery_password as unlock_recovery, Passphrase, VerifiedUnlock,
};
pub(in crate::bitlocker_service) struct UnlockContext<'a> {
    pub(in crate::bitlocker_service) case_conn: &'a Connection,
    pub(in crate::bitlocker_service) source: &'a super::super::source::BitLockerSource,
    pub(in crate::bitlocker_service) case_id: &'a CaseId,
    pub(in crate::bitlocker_service) data_source_id: &'a DataSourceId,
    pub(in crate::bitlocker_service) partition_index: u32,
    pub(in crate::bitlocker_service) runtimes: BitLockerRuntimeContext<'a>,
}

impl<'a> UnlockContext<'a> {
    pub(in crate::bitlocker_service) fn new(
        case_conn: &'a Connection,
        source: &'a super::super::source::BitLockerSource,
        runtimes: BitLockerRuntimeContext<'a>,
    ) -> Self {
        Self {
            case_conn,
            source,
            case_id: &source.case_id,
            data_source_id: &source.source.id,
            partition_index: source.partition_index(),
            runtimes,
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::bitlocker_service) enum UnlockMethod {
    Password,
    RecoveryPassword,
    MemoryImage,
}

impl UnlockMethod {
    pub(in crate::bitlocker_service) fn apply(
        self,
        window: &mut evidence_core::PartitionWindowReader,
        credential: &Passphrase,
    ) -> volume_bitlocker::Result<VerifiedUnlock> {
        match self {
            Self::Password => unlock_password(window, credential),
            Self::RecoveryPassword => unlock_recovery(window, credential),
            Self::MemoryImage => unreachable!("memory recovery does not use a passphrase"),
        }
    }

    pub(in crate::bitlocker_service) fn audit_name(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::RecoveryPassword => "recoveryPassword",
            Self::MemoryImage => "memoryImage",
        }
    }
}
