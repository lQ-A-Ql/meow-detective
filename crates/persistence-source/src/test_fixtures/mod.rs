//! Named semantic fixtures available only to opt-in tests.
use crate::session::{read_conn, write_conn};
use crate::{SourceReadAccess, SourceReadSession, SourceWriteAccess, SourceWriteSession};
use persistence_sqlite::{DbError, DbResult};

pub mod app_services;
pub mod evidence_access;
pub mod import_analysis;
mod wal_observation;
pub use wal_observation::*;
mod desktop;
mod observation;
pub use desktop::*;
pub use observation::{
    attach_source_scope_query_observer, SourceScopeQueryCounts, SourceScopeQueryObserver,
};

#[derive(Debug, serde::Serialize)]
pub struct ConnectionPolicy {
    pub page_size: i64,
    pub cache_size: i64,
    pub synchronous: i64,
    pub wal_autocheckpoint: i64,
    pub temp_store: i64,
    pub query_only: bool,
    pub journal_mode: String,
}

pub fn connection_policy(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<ConnectionPolicy> {
    let conn = read_conn(access);
    Ok(ConnectionPolicy {
        page_size: conn.pragma_query_value(None, "page_size", |r| r.get(0))?,
        cache_size: conn.pragma_query_value(None, "cache_size", |r| r.get(0))?,
        synchronous: conn.pragma_query_value(None, "synchronous", |r| r.get(0))?,
        wal_autocheckpoint: conn.pragma_query_value(None, "wal_autocheckpoint", |r| r.get(0))?,
        temp_store: conn.pragma_query_value(None, "temp_store", |r| r.get(0))?,
        query_only: conn.pragma_query_value(None, "query_only", |r| r.get(0))?,
        journal_mode: conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?,
    })
}

pub fn disable_busy_wait(access: &(impl SourceWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(access).busy_timeout(std::time::Duration::ZERO)?;
    Ok(())
}

pub fn passive_checkpoint(access: &(impl SourceWriteAccess + ?Sized)) -> DbResult<(u32, u64, u64)> {
    Ok(
        write_conn(access).query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?,
    )
}

pub fn probe_read_only_write(access: &SourceReadSession) -> DbResult<()> {
    read_conn(access).execute(
        "INSERT INTO source_meta(key,value) VALUES('readonly-probe','1')",
        [],
    )?;
    Ok(())
}

pub fn source_control_changes(access: &(impl SourceReadAccess + ?Sized)) -> u64 {
    read_conn(access).total_changes()
}
pub fn source_control_is_read_only(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<bool> {
    Ok(read_conn(access).is_readonly("main")?)
}

pub fn bare_source_session() -> DbResult<SourceWriteSession> {
    Ok(SourceWriteSession::from_connection(
        rusqlite::Connection::open_in_memory()?,
    ))
}

pub fn remove_source_identity(access: &(impl SourceWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(access).execute("DELETE FROM source_meta WHERE key='data_source_id'", [])?;
    Ok(())
}

pub fn set_source_kind(
    access: &(impl SourceWriteAccess + ?Sized),
    id: &domain::DataSourceId,
    kind: domain::DataSourceKind,
) -> DbResult<()> {
    let value = serde_json::to_value(kind).map_err(|e| DbError::System(e.to_string()))?;
    let value = value
        .as_str()
        .ok_or_else(|| DbError::System("source kind is not text".into()))?;
    write_conn(access).execute(
        "UPDATE data_sources SET kind=?1 WHERE id=?2",
        rusqlite::params![value, id.0],
    )?;
    Ok(())
}

pub fn count_analysis_checkpoints(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(read_conn(access).query_row(
        "SELECT COUNT(*) FROM source_meta WHERE key GLOB 'analysis_candidate_scan:*'",
        [],
        |r| r.get(0),
    )?)
}

pub fn clear_analysis_candidate_scan_checkpoints(
    access: &(impl SourceWriteAccess + ?Sized),
) -> DbResult<()> {
    write_conn(access).execute(
        "DELETE FROM source_meta WHERE key GLOB 'analysis_candidate_scan:*'",
        [],
    )?;
    Ok(())
}

pub fn remove_complete_analysis_checkpoints(
    access: &(impl SourceWriteAccess + ?Sized),
) -> DbResult<()> {
    write_conn(access).execute(
        "DELETE FROM source_meta WHERE key GLOB 'analysis_candidate_scan:complete:*'",
        [],
    )?;
    Ok(())
}

pub fn assert_detail_tables_absent(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<bool> {
    Ok(!read_conn(access).query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name IN ('artifacts','file_entries','timeline_events'))",[],|r|r.get::<_,bool>(0))?)
}

pub fn set_analysis_control_commit_failure(
    access: &(impl SourceWriteAccess + ?Sized),
    enabled: bool,
) -> DbResult<()> {
    let conn = write_conn(access);
    conn.execute_batch("DROP TRIGGER IF EXISTS fixture_reject_analysis_control;")?;
    if enabled {
        conn.execute_batch("CREATE TRIGGER fixture_reject_analysis_control BEFORE INSERT ON source_meta WHEN NEW.key GLOB 'analysis_candidate_scan:*' BEGIN SELECT RAISE(ABORT,'analysis control commit failure'); END;")?;
    }
    Ok(())
}

pub fn count_diagnostic_analysis_checkpoints(
    access: &(impl SourceReadAccess + ?Sized),
) -> DbResult<u64> {
    Ok(read_conn(access).query_row(
        "SELECT COUNT(*) FROM source_meta WHERE key GLOB 'analysis_candidate_scan:diagnostic:*'",
        [],
        |r| r.get(0),
    )?)
}

pub fn count_clean_analysis_checkpoints(
    access: &(impl SourceReadAccess + ?Sized),
) -> DbResult<u64> {
    Ok(read_conn(access).query_row(
        "SELECT COUNT(*) FROM source_meta WHERE key GLOB 'analysis_candidate_scan:clean:*'",
        [],
        |r| r.get(0),
    )?)
}

pub fn count_complete_analysis_checkpoints(
    access: &(impl SourceReadAccess + ?Sized),
) -> DbResult<u64> {
    Ok(read_conn(access).query_row(
        "SELECT COUNT(*) FROM source_meta WHERE key GLOB 'analysis_candidate_scan:complete:*'",
        [],
        |r| r.get(0),
    )?)
}

pub fn remove_native_catalog_publication_result(
    access: &(impl SourceWriteAccess + ?Sized),
) -> DbResult<()> {
    write_conn(access).execute(
        "DELETE FROM source_meta WHERE key='native-catalog:publication-result:v1'",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/checkpoint_fixture_prefix.rs"]
mod tests;
