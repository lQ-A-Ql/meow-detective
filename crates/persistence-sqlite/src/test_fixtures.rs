//! Opt-in semantic fixtures for exercising persistence boundaries from downstream tests.
//!
//! Fixture operations preserve the opaque case-session boundary. SQL text and SQLite
//! connections remain private to the persistence owner.

use crate::{CaseWriteAccess, CaseWriteSession, DbResult};

pub mod app_services;
pub mod audit;
pub mod ceph_fs_lineage;
pub mod ceph_rbd_lineage;
pub mod concurrency;
pub mod desktop;
pub mod errors;
pub mod evidence;
pub mod import_pipeline;
pub mod lineage;
pub mod metadata;
pub mod provenance;
pub mod reconstruction;
pub mod runtime;
pub mod source_kernel;
pub mod structure;

/// Insert the minimal registered case row used by persistence contract fixtures.
pub fn insert_case(
    session: &(impl CaseWriteAccess + ?Sized),
    id: &str,
    name: &str,
) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("INSERT INTO cases (id, name) VALUES (?1, ?2)", [id, name])?;
    Ok(())
}

/// Insert a registered source while retaining the schema defaults under test.
pub fn insert_source(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    id: &str,
    name: &str,
    kind: &str,
    source_path: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "INSERT INTO data_sources (id, case_id, name, kind, source_path)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![id, case_id, name, kind, source_path],
    )?;
    Ok(())
}

/// Cause binding inserts to fail so callers can verify task/binding atomicity.
pub fn set_mcp_binding_insert_failure(session: &CaseWriteSession, enabled: bool) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.execute_batch("DROP TRIGGER IF EXISTS temp.fail_mcp_binding_insert;")?;
    if enabled {
        conn.execute_batch(
            "CREATE TEMP TRIGGER fail_mcp_binding_insert
             BEFORE INSERT ON mcp_task_bindings
             BEGIN SELECT RAISE(ABORT, 'injected MCP binding failure'); END;",
        )?;
    }
    Ok(())
}

/// Terminate a child fixture process immediately before its MCP binding insert.
pub fn exit_before_mcp_binding(session: &CaseWriteSession, exit_code: i32) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.create_scalar_function(
        "fixture_exit_before_mcp_binding",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        move |_| -> rusqlite::Result<i32> { std::process::exit(exit_code) },
    )?;
    conn.execute_batch(
        "CREATE TEMP TRIGGER fixture_exit_before_mcp_binding
         BEFORE INSERT ON mcp_task_bindings
         BEGIN SELECT fixture_exit_before_mcp_binding(); END;",
    )?;
    Ok(())
}
