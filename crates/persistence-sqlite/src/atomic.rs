//! Private atomic write scopes shared by repository implementations.

use crate::DbResult;
use rusqlite::Connection;
use std::ops::Deref;

pub(crate) struct AtomicWrite<'a> {
    connection: &'a Connection,
    active: bool,
}

impl<'a> AtomicWrite<'a> {
    pub(crate) fn new(connection: &'a Connection) -> DbResult<Self> {
        connection.execute_batch("SAVEPOINT case_repository_write")?;
        Ok(Self {
            connection,
            active: true,
        })
    }

    pub(crate) fn commit(mut self) -> DbResult<()> {
        self.connection
            .execute_batch("RELEASE SAVEPOINT case_repository_write")?;
        self.active = false;
        Ok(())
    }
}

impl Deref for AtomicWrite<'_> {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        self.connection
    }
}

impl Drop for AtomicWrite<'_> {
    fn drop(&mut self) {
        if self.active {
            let _ = self.connection.execute_batch(
                "ROLLBACK TO SAVEPOINT case_repository_write; RELEASE SAVEPOINT case_repository_write",
            );
        }
    }
}
