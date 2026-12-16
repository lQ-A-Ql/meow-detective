//! Retained analysis worker files used by downstream import isolation regressions.
use persistence_sqlite::DbResult;
use std::path::Path;

pub struct RetainedAnalysisWorker {
    connection: rusqlite::Connection,
}

impl RetainedAnalysisWorker {
    pub fn create(path: &Path, worker: usize, merged: bool, processed: u64) -> DbResult<Self> {
        let connection = rusqlite::Connection::open(path)?;
        connection.execute_batch(
            "CREATE TABLE index_docs(
                file_id TEXT PRIMARY KEY, path TEXT NOT NULL, text TEXT NOT NULL,
                language TEXT NOT NULL, truncated INTEGER NOT NULL
             );
             CREATE TABLE worker_meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        connection.execute(
            "INSERT INTO index_docs(file_id,path,text,language,truncated)
             VALUES(?1,?1,'retained staging row','unknown',0)",
            [format!("retained-{worker}")],
        )?;
        for (key, value) in [
            ("status", "done".to_owned()),
            ("merged", merged.to_string()),
            ("worker_count", "2".to_owned()),
            ("processed_count", processed.to_string()),
        ] {
            connection.execute(
                "INSERT INTO worker_meta(key,value) VALUES(?1,?2)",
                [key, &value],
            )?;
        }
        Ok(Self { connection })
    }

    pub fn document_count(&self) -> DbResult<u64> {
        Ok(self
            .connection
            .query_row("SELECT COUNT(*) FROM index_docs", [], |row| row.get(0))?)
    }

    pub fn metadata(&self, key: &str) -> DbResult<String> {
        Ok(self.connection.query_row(
            "SELECT value FROM worker_meta WHERE key=?1",
            [key],
            |row| row.get(0),
        )?)
    }
}
