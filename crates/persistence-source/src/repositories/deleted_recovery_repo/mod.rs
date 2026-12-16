mod hash_query;
mod query;
mod records;
mod validation;
mod write;

pub use records::{
    DeletedRecoveryAggregate, DeletedRecoveryHashAlgorithm, DeletedRecoveryPageRecord,
    DeletedRecoveryRecord, RecoveryIssueRecord, RecoveryRangeRecord, RecoveryScanRecord,
};

use rusqlite::Connection;
use std::marker::PhantomData;

use crate::session::{ReadOnly, SourceAccessMode, SourceReadAccess};

pub struct DeletedRecoveryRepo<'a, M: SourceAccessMode = ReadOnly> {
    conn: &'a Connection,
    _mode: PhantomData<M>,
}

impl<'a, M: SourceAccessMode> DeletedRecoveryRepo<'a, M> {
    pub fn new(session: &'a (impl SourceReadAccess<Mode = M> + ?Sized)) -> Self {
        Self {
            conn: crate::session::read_conn(session),
            _mode: PhantomData,
        }
    }
}
