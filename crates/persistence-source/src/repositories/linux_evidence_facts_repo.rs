use domain::DataSourceId;
use persistence_sqlite::{DbError, DbResult};
use rusqlite::Connection;
use std::marker::PhantomData;

use crate::session::{ReadOnly, SourceAccessMode, SourceReadAccess, SourceWriteMode};

pub struct LinuxEvidenceFactsRepo<'a, M: SourceAccessMode = ReadOnly> {
    conn: &'a Connection,
    _mode: PhantomData<M>,
}

impl<'a, M: SourceAccessMode> LinuxEvidenceFactsRepo<'a, M> {
    pub fn new(session: &'a (impl SourceReadAccess<Mode = M> + ?Sized)) -> Self {
        Self {
            conn: crate::session::read_conn(session),
            _mode: PhantomData,
        }
    }

    pub fn find_json(&self, data_source_id: &DataSourceId) -> DbResult<Option<String>> {
        let result = self.conn.query_row(
            "SELECT facts_json
             FROM linux_evidence_facts
             WHERE data_source_id = ?1 AND schema_version = 1",
            [data_source_id.0.as_str()],
            |row| row.get::<_, String>(0),
        );
        match result {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(DbError::from(error)),
        }
    }
}

impl<M: SourceWriteMode> LinuxEvidenceFactsRepo<'_, M> {
    pub fn replace_json(&self, data_source_id: &DataSourceId, facts_json: &str) -> DbResult<()> {
        self.conn.execute(
            "INSERT INTO linux_evidence_facts
                 (data_source_id, schema_version, facts_json)
             VALUES (?1, 1, ?2)
             ON CONFLICT(data_source_id) DO UPDATE SET
                 facts_json = excluded.facts_json,
                 updated_at = datetime('now')",
            rusqlite::params![data_source_id.0, facts_json],
        )?;
        Ok(())
    }
}
