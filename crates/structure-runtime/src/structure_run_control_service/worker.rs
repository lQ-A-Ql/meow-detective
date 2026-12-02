use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use domain::{
    structure::{RunOwner, RunState},
    CaseId, JobId,
};
use persistence_sqlite::repositories::{
    job_repo::JobRepo,
    structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
    structure_run_repo::{RunRecord, StructureRunRepo},
};
use rusqlite::{params, Transaction, TransactionBehavior};

use crate::structure_runtime::RuntimeCapabilityPort;

use crate::structure_run_service::{execute_structure_run, StructureRunExecution};

use super::{metadata, Result, StructureRunControlError};

pub(super) struct ScheduledRun {
    pub database: PathBuf,
    pub case_root: PathBuf,
    pub case_id: CaseId,
    pub owner: RunOwner,
    pub job: JobId,
    pub capabilities: Arc<dyn RuntimeCapabilityPort>,
}

pub(super) fn execute(job: ScheduledRun, cancel: Arc<AtomicBool>) -> Result<()> {
    let connection = source_kernel::connection::open_existing_case_db(&job.database)?;
    let outcome = execute_owned(&connection, &job, &cancel);
    if let Err(error) = outcome {
        interrupt(&connection, &job)?;
        return Err(error);
    }
    Ok(())
}

fn execute_owned(
    connection: &rusqlite::Connection,
    job: &ScheduledRun,
    cancel: &Arc<AtomicBool>,
) -> Result<()> {
    let record = metadata::run(connection, &job.case_id, &job.owner.key.run_id)?;
    if record.registration.owner != job.owner
        || record.state != RunState::Queued
        || metadata::job(connection, &record)? != job.job
    {
        return Err(StructureRunControlError::Unavailable);
    }
    if StructureRunControlRepo::new(connection)
        .snapshot(&job.owner)?
        .cancellation
        == Some(RunControlScope::Run)
    {
        cancel.store(true, Ordering::Release);
    }
    let jobs = JobRepo::new(connection);
    if !jobs.start(&job.job)? {
        let saved = jobs
            .find_by_id(&job.job)?
            .ok_or(StructureRunControlError::JobBinding)?;
        if saved.status != "cancelling" || !cancel.load(Ordering::Acquire) {
            return Err(StructureRunControlError::JobBinding);
        }
    }
    let state = execute_structure_run(StructureRunExecution {
        connection,
        case_root: &job.case_root,
        active_case_id: &job.case_id,
        owner: &job.owner,
        cancel,
        capabilities: job.capabilities.as_ref(),
    })?;
    publish(connection, &job.case_root, &job.owner, &job.job, state)
}

pub fn publish(
    connection: &rusqlite::Connection,
    case_root: &Path,
    owner: &RunOwner,
    job: &JobId,
    state: RunState,
) -> Result<()> {
    let record = require_outcome(connection, owner, job, state)?;
    if metadata::submission(&record)?.import_options.is_some() {
        crate::structure_import_service::publish_import_outcome(
            connection, case_root, owner, state,
        )?;
        return Ok(());
    }
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
        .map_err(persistence_sqlite::DbError::from)?;
    require_outcome(&transaction, owner, job, state)?;
    let failed: u32 = transaction
        .query_row(
            "SELECT COUNT(*) FROM structure_run_targets
         WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
            AND json_extract(result_json,'$.status') NOT IN ('verified','cancelled')",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
            |row| row.get(0),
        )
        .map_err(persistence_sqlite::DbError::from)?;
    let jobs = JobRepo::new(&transaction);
    let saved = jobs
        .find_by_id(job)?
        .ok_or(StructureRunControlError::JobBinding)?;
    let partial = state == RunState::Partial;
    if !matches!(saved.status.as_str(), "pending" | "running" | "cancelling") {
        if saved.status != job_state(state)
            || saved.failed_count != failed
            || saved.partial != partial
        {
            return Err(StructureRunControlError::JobBinding);
        }
        return Ok(());
    }
    jobs.update_outcome_counts(job, 0, 0, failed, partial)?;
    match state {
        RunState::Succeeded | RunState::Partial => {
            jobs.complete_committed(job, "Structure run completed")?
        }
        RunState::Cancelled => {
            jobs.cancel(job, "Structure run cancelled")?;
        }
        RunState::Failed | RunState::Interrupted => {
            jobs.fail_interrupted(job, "Structure run failed")?
        }
        _ => return Err(StructureRunControlError::InvalidRequest),
    }
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}

fn require_outcome(
    connection: &rusqlite::Connection,
    owner: &RunOwner,
    job: &JobId,
    state: RunState,
) -> Result<RunRecord> {
    let record = metadata::run(
        connection,
        &CaseId(owner.key.case_id.clone()),
        &owner.key.run_id,
    )?;
    if record.registration.owner != *owner
        || record.state != state
        || metadata::job(connection, &record)? != *job
        || !(state.is_terminal() || state == RunState::Interrupted)
    {
        return Err(StructureRunControlError::Unavailable);
    }
    Ok(record)
}

fn interrupt(connection: &rusqlite::Connection, job: &ScheduledRun) -> Result<()> {
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
        .map_err(persistence_sqlite::DbError::from)?;
    let record = metadata::run(&transaction, &job.case_id, &job.owner.key.run_id)?;
    if record.registration.owner != job.owner || metadata::job(&transaction, &record)? != job.job {
        return Err(StructureRunControlError::Unavailable);
    }
    if matches!(record.state, RunState::Queued | RunState::Running) {
        StructureRunRepo::new(&transaction).transition_in_transaction(
            &job.owner,
            record.state,
            RunState::Interrupted,
        )?;
    }
    JobRepo::new(&transaction).fail_interrupted(&job.job, "Structure run execution interrupted")?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}

fn job_state(state: RunState) -> &'static str {
    match state {
        RunState::Succeeded | RunState::Partial => "completed",
        RunState::Cancelled => "cancelled",
        _ => "failed",
    }
}
