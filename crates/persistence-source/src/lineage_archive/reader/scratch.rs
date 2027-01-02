use super::super::{Error, Result};
use persistence_sqlite::DbError;
use std::sync::atomic::{AtomicBool, Ordering};

pub(in crate::lineage_archive) fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Database(DbError::ReadCancelled))
    } else {
        Ok(())
    }
}
