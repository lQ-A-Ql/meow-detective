use crate::connection::{DbError, DbResult};
use rusqlite::Connection;

// Each domain is one SQL batch. Keep complete table definitions beside their constraints.
macro_rules! baseline {
    ($domain:literal, $($part:literal),+ $(,)?) => {
        (
            concat!("format3_", $domain),
            concat!(
                include_str!(concat!("scripts/", $domain, ".sql")),
                $("\n", include_str!(concat!("scripts/", $domain, "/", $part, ".sql")),)+
            ),
        )
    };
}

pub(crate) const MIGRATIONS: &[(&str, &str)] = &[
    baseline!(
        "case",
        "audit",
        "investigation",
        "jobs",
        "fingerprints",
        "ledger",
        "mcp",
        "storage",
        "recovery",
    ),
    baseline!(
        "evidence",
        "processing",
        "catalog",
        "bitlocker",
        "import_batches",
        "nested",
        "tasks",
        "capability",
        "ranges",
        "revisions",
        "external",
    ),
    baseline!("analysis", "entities", "merge", "relationships"),
    baseline!(
        "topology",
        "storage",
        "environment",
        "links",
        "network",
        "ceph_rbd",
        "cephfs",
        "versions",
        "lvm",
        "snapshots",
    ),
    baseline!(
        "structure",
        "observations",
        "views",
        "activities",
        "namespace",
        "intakes",
        "receipts",
        "inputs",
        "control",
        "selection",
        "capabilities",
        "publication",
        "resume",
        "cancellation",
        "regeneration",
        "projection",
        "inventory",
        "budget",
    ),
    baseline!("lineage", "execution", "archives"),
];

pub(crate) use super::case_graph::run_all as run_case_graph_all;
pub const MIGRATION_COUNT: usize = MIGRATIONS.len();
pub use super::run_case::latest_version;
pub(crate) use super::run_case::{current_version, run_all};
pub use super::version::MigrationHistory;

pub(crate) fn run_migrations(conn: &Connection, migrations: &[(&str, &str)]) -> DbResult<u32> {
    let pending = conn.pending_migrations(migrations)?;
    if pending.is_empty() {
        return Ok(0);
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        );",
    )?;
    for &(name, sql) in pending {
        tx.execute_batch(sql)
            .map_err(|e| DbError::Migration(format!("Migration {name} failed: {e}")))?;
        tx.execute("INSERT INTO schema_migrations (name) VALUES (?1)", [name])
            .map_err(|e| DbError::Migration(format!("Failed to record migration {name}: {e}")))?;
    }
    tx.commit()?;
    Ok(pending.len() as u32)
}

#[cfg(test)]
#[path = "../../tests/unit/case_schema.rs"]
mod tests;
