use std::path::Path;

use persistence_sqlite::DbResult;
use rusqlite::Connection;
use sha2::{Digest, Sha256};

/// Disk-backed unique-id sorter preserving the benchmark's bounded memory use.
pub struct SearchIdSorter {
    conn: Connection,
}

impl SearchIdSorter {
    pub fn open(path: &Path) -> DbResult<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA cache_size=-16384;
             PRAGMA journal_mode=OFF;
             CREATE TABLE ids(id TEXT PRIMARY KEY) WITHOUT ROWID;
             BEGIN;",
        )?;
        Ok(Self { conn })
    }

    pub fn insert(&self, id: &str) -> DbResult<()> {
        self.conn.execute("INSERT INTO ids VALUES(?1)", [id])?;
        Ok(())
    }

    pub fn finish(self) -> DbResult<String> {
        self.conn.execute_batch("COMMIT")?;
        let mut hash = Sha256::new();
        let mut statement = self
            .conn
            .prepare("SELECT id FROM ids ORDER BY id COLLATE BINARY")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        for id in rows {
            hash.update(id?.as_bytes());
            hash.update(b"\n");
        }
        Ok(hex::encode(hash.finalize()))
    }
}
