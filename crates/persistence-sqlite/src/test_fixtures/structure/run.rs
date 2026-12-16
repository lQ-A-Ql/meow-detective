//! Semantic fixtures for structure-run storage, transaction, and query-cost contracts.

use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};

use domain::structure::RunOwner;
use rusqlite::params;

use crate::{
    session::{read_conn, write_conn},
    CaseReadAccess, CaseWriteAccess, CaseWriteSession, DbResult,
};

/// Structure-run tables and referential integrity after the production migration runner.
pub struct RunSchemaStatus {
    pub missing_tables: Vec<String>,
    pub foreign_key_violations: u64,
}

/// Repeat production migrations and expose the applied count for the idempotency contract.
pub fn repeat_run_schema_migrations(session: &CaseWriteSession) -> DbResult<u32> {
    crate::migrations::runner::run_all(write_conn(session))
}

pub fn run_schema_status(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<RunSchemaStatus> {
    let conn = read_conn(session);
    let mut missing_tables = Vec::new();
    for table in [
        "structure_runs",
        "structure_run_attempts",
        "structure_run_activity_definitions",
        "structure_run_activity_dependencies",
        "structure_run_activity_links",
        "structure_run_targets",
        "structure_run_activity_checkpoints",
        "structure_run_events",
    ] {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |row| row.get(0),
        )?;
        if !exists {
            missing_tables.push(table.to_owned());
        }
    }
    let foreign_key_violations =
        conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })?;
    Ok(RunSchemaStatus {
        missing_tables,
        foreign_key_violations,
    })
}

/// Register the import job referenced by a run's case-binding validation fixture.
pub fn insert_import_job(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    job_id: &str,
) -> DbResult<()> {
    write_conn(session).execute(
        "INSERT INTO jobs(id,case_id,kind) VALUES(?1,?2,'import')",
        params![job_id, case_id],
    )?;
    Ok(())
}

/// Configure writer admission for deterministic run-submission contention tests.
pub fn set_submission_busy_timeout(session: &CaseWriteSession, timeout: Duration) -> DbResult<()> {
    write_conn(session).busy_timeout(timeout)?;
    Ok(())
}

pub fn registered_run_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(
        read_conn(session)
            .query_row("SELECT COUNT(*) FROM structure_runs", [], |row| row.get(0))?,
    )
}

pub fn source_revision_count(
    session: &(impl CaseReadAccess + ?Sized),
    source_id: &str,
) -> DbResult<u64> {
    Ok(read_conn(session).query_row(
        "SELECT COUNT(*) FROM source_revisions WHERE source_id=?1",
        [source_id],
        |row| row.get(0),
    )?)
}

pub fn case_run_event_count(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> DbResult<u64> {
    Ok(read_conn(session).query_row(
        "SELECT COUNT(*) FROM structure_run_events WHERE case_id=?1",
        [case_id],
        |row| row.get(0),
    )?)
}

pub fn capability_role_counts(
    session: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    native_role: &str,
) -> DbResult<(u64, u64)> {
    Ok(read_conn(session).query_row(
        "SELECT COUNT(*),COUNT(*) FILTER(WHERE native_role=?4)
         FROM structure_run_capability_roles WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3",
        params![
            owner.key.case_id,
            owner.key.run_id,
            owner.attempt_id,
            native_role
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

/// Fixed corruption attempts whose rejection is part of the run-ledger storage contract.
#[derive(Debug, Clone, Copy)]
pub enum RunStorageCorruption {
    RequestDigest,
    RunOwner,
    AttemptOwner,
    TargetResult,
    EventPayload,
    NegativeEventSequence,
    OversizedEventSequence,
}

pub fn attempt_storage_corruption(
    session: &(impl CaseWriteAccess + ?Sized),
    corruption: RunStorageCorruption,
) -> DbResult<()> {
    let sql = match corruption {
        RunStorageCorruption::RequestDigest => {
            "UPDATE structure_runs SET request_sha256=printf('%064d',1)"
        }
        RunStorageCorruption::RunOwner => "UPDATE structure_runs SET owner_id='stolen-owner'",
        RunStorageCorruption::AttemptOwner => {
            "UPDATE structure_run_attempts SET owner_id='stolen-owner'"
        }
        RunStorageCorruption::TargetResult => "UPDATE structure_run_targets SET result_json='{}'",
        RunStorageCorruption::EventPayload => "UPDATE structure_run_events SET event_json='{}'",
        RunStorageCorruption::NegativeEventSequence => {
            "UPDATE structure_runs SET event_sequence=-1"
        }
        RunStorageCorruption::OversizedEventSequence => {
            "UPDATE structure_runs SET event_sequence=1e30"
        }
    };
    write_conn(session).execute(sql, [])?;
    Ok(())
}

/// Remove a registered case to exercise the run ledger's foreign-key cascade.
pub fn delete_run_case(session: &(impl CaseWriteAccess + ?Sized), case_id: &str) -> DbResult<()> {
    write_conn(session).execute("DELETE FROM cases WHERE id=?1", [case_id])?;
    Ok(())
}

/// Count SQLite virtual-machine operations within a typed run-query fixture scope.
/// The progress hook is removed before returning a value or resuming an operation panic.
pub fn measure_run_operations<T>(
    session: &mut CaseWriteSession,
    operation: impl FnOnce(&CaseWriteSession) -> T,
) -> DbResult<(T, u64)> {
    let operations = Arc::new(AtomicU64::new(0));
    let counter = operations.clone();
    session.test_connection_mut().progress_handler(
        1,
        Some(move || {
            counter.fetch_add(1, Ordering::Relaxed);
            false
        }),
    )?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| operation(session)));
    let cleanup = session
        .test_connection_mut()
        .progress_handler(0, None::<fn() -> bool>);
    match result {
        Ok(value) => {
            cleanup?;
            Ok((value, operations.load(Ordering::Relaxed)))
        }
        Err(payload) => std::panic::resume_unwind(payload),
    }
}
