//! Fixed graph snapshots and bounded sorters for import correctness oracles.

use crate::{session::read_conn, SourceReadAccess};
use persistence_sqlite::DbResult;
use rusqlite::{functions::FunctionFlags, Connection};
use sha2::{Digest, Sha256};
use std::path::Path;

/// Owned oracle cell values. SQLite types are not part of the downstream API.
#[derive(Debug, Clone, PartialEq)]
pub enum BenchmarkValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

#[derive(Debug, Clone, Copy)]
pub enum GraphQuery {
    Nodes,
    Edges,
}

impl GraphQuery {
    pub const fn canonical_identity_columns(self) -> &'static [usize] {
        match self {
            Self::Nodes => &[0],
            Self::Edges => &[0, 1, 2],
        }
    }

    fn sql(self) -> &'static str {
        match self {
            Self::Nodes => "SELECT id, node_type, label, summary, tags FROM graph_nodes",
            Self::Edges => "SELECT id, source_id, target_id, edge_type, confidence, provenance FROM graph_edges",
        }
    }
}

fn cell(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<BenchmarkValue> {
    Ok(match row.get::<_, rusqlite::types::Value>(column)? {
        rusqlite::types::Value::Null => BenchmarkValue::Null,
        rusqlite::types::Value::Integer(value) => BenchmarkValue::Integer(value),
        rusqlite::types::Value::Real(value) => BenchmarkValue::Real(value),
        rusqlite::types::Value::Text(value) => BenchmarkValue::Text(value),
        rusqlite::types::Value::Blob(value) => BenchmarkValue::Blob(value),
    })
}

pub fn graph_rows(
    session: &(impl SourceReadAccess + ?Sized),
    query: GraphQuery,
) -> DbResult<Vec<Vec<BenchmarkValue>>> {
    let mut statement = read_conn(session).prepare(query.sql())?;
    let columns = statement.column_count();
    let rows = statement.query_map([], |row| {
        (0..columns).map(|index| cell(row, index)).collect()
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn configure_graph_normalizer(
    session: &(impl SourceReadAccess + ?Sized),
    normalize: impl Fn(&str) -> String + Send + 'static,
) -> DbResult<()> {
    let conn = read_conn(session);
    conn.execute_batch("PRAGMA cache_size=-16384; PRAGMA temp_store=FILE; PRAGMA threads=1;")?;
    conn.create_scalar_function(
        "benchmark_identity",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        move |context| {
            let value = context.get::<String>(0)?;
            Ok(normalize(&value))
        },
    )?;
    Ok(())
}

pub fn graph_fingerprint(
    session: &(impl SourceReadAccess + ?Sized),
    queries: &[GraphQuery],
    normalize: impl Fn(&str) -> String,
) -> DbResult<(u64, String)> {
    let mut hasher = Sha256::new();
    let mut count = 0;
    for query in queries {
        let mut statement = read_conn(session)
            .prepare(&format!("{} ORDER BY benchmark_identity(id)", query.sql()))?;
        let columns = statement.column_count();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let values = (0..columns)
                .map(|index| {
                    Ok(match cell(row, index)? {
                        BenchmarkValue::Null => serde_json::json!(["null"]),
                        BenchmarkValue::Integer(value) => serde_json::json!(["integer", value]),
                        BenchmarkValue::Real(value) => serde_json::json!(["real", value]),
                        BenchmarkValue::Text(value)
                            if query.canonical_identity_columns().contains(&index) =>
                        {
                            serde_json::json!(["text", normalize(&value)])
                        }
                        BenchmarkValue::Text(value) => serde_json::json!(["text", value]),
                        BenchmarkValue::Blob(value) => {
                            serde_json::json!(["blob", hex::encode(value)])
                        }
                    })
                })
                .collect::<rusqlite::Result<Vec<_>>>()?;
            hasher.update(serde_json::to_vec(&values).expect("serialize oracle cells"));
            hasher.update(b"\n");
            count += 1;
        }
    }
    Ok((count, hex::encode(hasher.finalize())))
}

/// Disk-backed unique-id sorter preserving the benchmark's bounded memory use.
pub struct SearchIdSorter {
    conn: Connection,
}
impl SearchIdSorter {
    pub fn open(path: &Path) -> DbResult<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA cache_size=-16384; PRAGMA journal_mode=OFF; CREATE TABLE ids(id TEXT PRIMARY KEY) WITHOUT ROWID; BEGIN;")?;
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
