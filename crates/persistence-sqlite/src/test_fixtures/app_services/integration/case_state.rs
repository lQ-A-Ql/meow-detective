//! Typed case fixtures for recovery, ownership, and persistence assertions.

use crate::{CaseReadAccess, CaseWriteAccess, DbResult};
use rusqlite::params;

pub fn drop_followup_projections(session: &impl CaseWriteAccess) -> DbResult<()> {
    crate::session::write_conn(session).execute("DROP TABLE structure_followup_projections", [])?;
    Ok(())
}

pub fn corrupt_first_investigation_step(session: &impl CaseWriteAccess) -> DbResult<()> {
    crate::session::write_conn(session).execute("UPDATE investigation_steps SET params_json='invalid-json' WHERE id=(SELECT id FROM investigation_steps LIMIT 1)", [])?;
    Ok(())
}

pub fn replace_import_member_source(
    session: &impl CaseWriteAccess,
    set: &str,
    index: u32,
    source: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute("UPDATE linux_import_set_members SET data_source_id=?1 WHERE import_set_id=?2 AND member_index=?3", params![source, set, index])?;
    Ok(())
}

pub fn set_catalog_publication_digest(
    session: &impl CaseWriteAccess,
    source: &str,
    digest: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE data_source_catalog_publications SET catalog_digest=?1 WHERE data_source_id=?2",
        params![digest, source],
    )?;
    Ok(())
}

pub fn prepare_catalog_recovery(session: &impl CaseWriteAccess, source: &str) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.execute("UPDATE data_source_catalog_publications SET state='prepared', published_at=NULL WHERE data_source_id=?1", [source])?;
    conn.execute("UPDATE data_source_processing_phases SET state='running', completed_at=NULL, lease_expires_at='2000-01-01 00:00:00' WHERE data_source_id=?1 AND phase='catalog'", [source])?;
    Ok(())
}

pub fn reset_catalog_phase(session: &impl CaseWriteAccess, source: &str) -> DbResult<()> {
    crate::session::write_conn(session).execute("UPDATE data_source_processing_phases SET state='pending', owner_id=NULL, attempt_id=NULL, stats_json='{}', last_error=NULL, started_at=NULL, completed_at=NULL, heartbeat_at=NULL, lease_expires_at=NULL, updated_at=datetime('now') WHERE data_source_id=?1 AND phase='catalog'", [source])?;
    Ok(())
}

pub fn released_artifact_reference_at(
    session: &impl CaseReadAccess,
    reference: &str,
) -> DbResult<Option<String>> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT released_at FROM artifact_references WHERE reference_id=?1",
        [reference],
        |row| row.get(0),
    )?)
}

pub fn entity_resolution_counts(session: &impl CaseReadAccess) -> DbResult<(i64, i64)> {
    let conn = crate::session::read_conn(session);
    Ok((
        conn.query_row("SELECT COUNT(*) FROM resolved_entities", [], |row| {
            row.get(0)
        })?,
        conn.query_row("SELECT COUNT(*) FROM entity_merge_log", [], |row| {
            row.get(0)
        })?,
    ))
}

pub fn remove_latest_case_migration(session: &impl CaseWriteAccess) -> DbResult<usize> {
    Ok(crate::session::write_conn(session).execute(
        "DELETE FROM schema_migrations WHERE name=?1",
        [crate::runner::latest_version()],
    )?)
}

pub fn latest_case_migration_count(session: &impl CaseReadAccess) -> DbResult<i64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE name=?1",
        [crate::runner::latest_version()],
        |row| row.get(0),
    )?)
}

pub fn case_detail_table_presence(session: &impl CaseReadAccess) -> DbResult<[bool; 3]> {
    let conn = crate::session::read_conn(session);
    Ok([
        conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='file_entries')", [], |row| row.get(0))?,
        conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='artifacts')", [], |row| row.get(0))?,
        conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='timeline_events')", [], |row| row.get(0))?,
    ])
}

pub fn fail_data_source_delete_audit(session: &impl CaseWriteAccess) -> DbResult<()> {
    crate::session::write_conn(session).execute_batch("CREATE TEMP TRIGGER fail_datasource_delete_audit BEFORE INSERT ON audit_log WHEN NEW.action='datasource.delete' BEGIN SELECT RAISE(ABORT, 'injected audit failure'); END;")?;
    Ok(())
}

/// Recreate the legacy global-detail shape rejected by the case-open boundary.
pub fn seed_legacy_global_file_table(session: &impl CaseWriteAccess, case: &str) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.execute("INSERT INTO data_sources (id,case_id,name,kind,source_path,storage_model,platform) VALUES ('legacy-ds',?1,'Legacy source','logical_directory','D:/legacy','source_db','windows')", [case])?;
    conn.execute_batch("CREATE TABLE IF NOT EXISTS file_entries (id TEXT PRIMARY KEY,parent_id TEXT,data_source_id TEXT NOT NULL,path TEXT NOT NULL,name TEXT NOT NULL,entry_type TEXT NOT NULL,size INTEGER,deleted INTEGER NOT NULL DEFAULT 0,hidden INTEGER NOT NULL DEFAULT 0,system INTEGER NOT NULL DEFAULT 0); INSERT INTO file_entries (id,parent_id,data_source_id,path,name,entry_type,size,deleted,hidden,system) VALUES ('legacy-file',NULL,'legacy-ds','/','/','directory',NULL,0,0,0);")?;
    Ok(())
}
