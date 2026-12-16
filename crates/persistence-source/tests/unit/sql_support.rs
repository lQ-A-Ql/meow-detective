//! SQL assertions for owner-private persistence tests only.
use rusqlite::{Connection, Params, Row, Statement};

pub(crate) trait SqlTestAccess {
    fn sql_connection(&self) -> &Connection;

    fn execute<P: Params>(&self, sql: &str, params: P) -> rusqlite::Result<usize> {
        self.sql_connection().execute(sql, params)
    }

    fn execute_batch(&self, sql: &str) -> rusqlite::Result<()> {
        self.sql_connection().execute_batch(sql)
    }

    fn query_row<T, P: Params, F>(&self, sql: &str, params: P, map: F) -> rusqlite::Result<T>
    where
        F: FnOnce(&Row<'_>) -> rusqlite::Result<T>,
    {
        self.sql_connection().query_row(sql, params, map)
    }

    fn prepare(&self, sql: &str) -> rusqlite::Result<Statement<'_>> {
        self.sql_connection().prepare(sql)
    }

    fn is_autocommit(&self) -> bool {
        self.sql_connection().is_autocommit()
    }
}

impl SqlTestAccess for crate::SourceWriteSession {
    fn sql_connection(&self) -> &Connection {
        crate::session::write_conn(self)
    }
}

impl SqlTestAccess for crate::SourceReadSession {
    fn sql_connection(&self) -> &Connection {
        crate::session::read_conn(self)
    }
}

impl SqlTestAccess for crate::SourceWriteTx<'_> {
    fn sql_connection(&self) -> &Connection {
        crate::session::write_conn(self)
    }
}

impl SqlTestAccess for crate::SourceReadSnapshot<'_> {
    fn sql_connection(&self) -> &Connection {
        crate::session::read_conn(self)
    }
}

impl SqlTestAccess for crate::staging::StagingSession {
    fn sql_connection(&self) -> &Connection {
        crate::staging::session::read_conn(self)
    }
}

impl SqlTestAccess for crate::staging::StagingTx<'_> {
    fn sql_connection(&self) -> &Connection {
        crate::staging::session::read_conn(self)
    }
}
