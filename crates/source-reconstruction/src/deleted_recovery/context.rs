use std::path::Path;
use std::sync::Arc;

use domain::{
    deleted_recovery::{DeletedRecoveryContentRange, DeletedRecoveryExport, DeletedRecoveryRun},
    CaseId, DataSourceId,
};
use persistence_sqlite::{CaseReadAccess, CaseReadView};

use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;

use super::DeletedRecoveryError;

/// Source-bound capabilities shared by deleted-recovery operations.
///
/// BitLocker keys remain in the process registry. This context only retains a
/// reference-counted capability and never persists credentials or plaintext.
pub struct DeletedRecoveryContext<'a> {
    pub(super) case_conn: CaseReadView<'a>,
    pub(super) case_root: &'a Path,
    pub(super) case_id: &'a CaseId,
    pub(super) data_source_id: &'a DataSourceId,
    pub(super) bitlocker_runtime: Option<Arc<BitLockerUnlockRegistry>>,
}

impl<'a> DeletedRecoveryContext<'a> {
    #[must_use]
    pub fn new(
        case_conn: &'a (impl CaseReadAccess + ?Sized),
        case_root: &'a Path,
        case_id: &'a CaseId,
        data_source_id: &'a DataSourceId,
    ) -> Self {
        Self {
            case_conn: case_conn.read(),
            case_root,
            case_id,
            data_source_id,
            bitlocker_runtime: None,
        }
    }

    #[must_use]
    pub fn with_bitlocker_runtime(mut self, runtime: Arc<BitLockerUnlockRegistry>) -> Self {
        self.bitlocker_runtime = Some(runtime);
        self
    }

    pub fn run(
        &self,
        partition_index: Option<u32>,
    ) -> Result<DeletedRecoveryRun, DeletedRecoveryError> {
        super::scan::run_deleted_recovery_in_context(self, partition_index)
    }

    pub fn read_range(
        &self,
        recovery_id: &str,
        offset: u64,
        length: u32,
    ) -> Result<DeletedRecoveryContentRange, DeletedRecoveryError> {
        super::content::read_deleted_recovery_range_in_context(self, recovery_id, offset, length)
    }

    pub fn export(
        &self,
        recovery_id: &str,
        destination_path: &Path,
        overwrite: bool,
    ) -> Result<DeletedRecoveryExport, DeletedRecoveryError> {
        super::export::export_deleted_recovery_in_context(
            self,
            recovery_id,
            destination_path,
            overwrite,
        )
    }
}
