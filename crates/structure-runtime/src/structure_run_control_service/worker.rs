use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use domain::{
    structure::{RunOwner, RunState, StructureSubmission},
    CaseId, JobId,
};
use persistence_sqlite::repositories::{
    job_repo::JobRepo,
    structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
    structure_run_repo::{RunRecord, StructureRunRepo},
};
use rusqlite::{params, Transaction, TransactionBehavior};

use crate::structure_runtime::RuntimeCapabilityPort;

use crate::structure_run_service::{execute_validated_run, StructureRunExecution, ValidatedRun};
use import_core::import_job_coordinator::{ImportGroupGateError, ImportGroupLease};

use super::{metadata, Result, StructureRunControlError};

pub(super) struct ScheduledRun {
    pub database: PathBuf,
    pub case_root: PathBuf,
    pub case_id: CaseId,
    pub owner: RunOwner,
    pub capabilities: Arc<dyn RuntimeCapabilityPort>,
    pub cancellation: source_kernel::task_runtime::TaskCancellationScope,
}

pub(super) fn execute(job: ScheduledRun, cancel: Arc<AtomicBool>) -> Result<()> {
    let connection = source_kernel::connection::open_existing_case_db(&job.database)?;
    execute_and_publish(
        StructureRunExecution {
            connection: &connection,
            case_root: &job.case_root,
            active_case_id: &job.case_id,
            owner: &job.owner,
            cancel: &cancel,
            capabilities: job.capabilities.as_ref(),
        },
        Some(job.cancellation),
        || {},
    )?;
    Ok(())
}

pub fn execute_and_publish(
    execution: StructureRunExecution<'_>,
    cancellation: Option<source_kernel::task_runtime::TaskCancellationScope>,
    started: impl FnOnce(),
) -> Result<RunState> {
    if execution.owner.key.case_id != execution.active_case_id.0 {
        return Err(StructureRunControlError::Unavailable);
    }
    let mut run = metadata::run(
        execution.connection,
        execution.active_case_id,
        &execution.owner.key.run_id,
    )?;
    run.cancellation = cancellation;
    execute_validated_and_publish(execution, &run, started)
}

pub(super) fn execute_validated_and_publish(
    execution: StructureRunExecution<'_>,
    run: &ValidatedRun,
    started: impl FnOnce(),
) -> Result<RunState> {
    let connection = execution.connection;
    let owner = execution.owner;
    let root = execution.case_root;
    run.require_queued(owner)
        .map_err(|_| StructureRunControlError::Unavailable)?;
    let _import_group = match acquire_import_group(connection, root, owner, run, execution.cancel) {
        Ok(group) => group,
        Err(StructureRunControlError::Cancelled) => return Ok(RunState::Cancelled),
        Err(error) => return Err(error),
    };
    let job = begin_job(&execution, run)?;
    started();
    match execute_validated_run(execution, run) {
        Ok(state) => {
            publish_validated(connection, root, owner, &job, state, run)?;
            Ok(state)
        }
        Err(error) => {
            tracing::error!(
                run_id = %owner.key.run_id,
                attempt_id = %owner.attempt_id,
                error = ?error,
                "Structure run execution failed"
            );
            interrupt_job_outcome(connection, root, owner, &job, run)?;
            Err(error.into())
        }
    }
}

fn acquire_import_group(
    connection: &rusqlite::Connection,
    root: &Path,
    owner: &RunOwner,
    run: &ValidatedRun,
    cancel: &Arc<AtomicBool>,
) -> Result<Option<ImportGroupLease>> {
    if run.submission.import_options.is_none() {
        return Ok(None);
    }
    match import_core::import_job_coordinator::acquire_import_group_slot(&owner.key.case_id, cancel)
    {
        Ok(lease) => Ok(Some(lease)),
        Err(ImportGroupGateError::Cancelled) => {
            settle_queued(connection, root, owner, run, RunState::Cancelled)?;
            Err(StructureRunControlError::Cancelled)
        }
        Err(ImportGroupGateError::TimedOut) => {
            settle_queued(connection, root, owner, run, RunState::Failed)?;
            Err(StructureRunControlError::ImportAdmissionTimeout)
        }
    }
}

fn settle_queued(
    connection: &rusqlite::Connection,
    root: &Path,
    owner: &RunOwner,
    run: &ValidatedRun,
    state: RunState,
) -> Result<()> {
    StructureRunRepo::new(connection).transition(owner, RunState::Queued, state)?;
    let job = JobId(
        run.record
            .registration
            .job_id
            .clone()
            .ok_or(StructureRunControlError::JobBinding)?,
    );
    publish(connection, root, owner, &job, state)
}

fn begin_job(execution: &StructureRunExecution<'_>, run: &ValidatedRun) -> Result<JobId> {
    let transaction =
        Transaction::new_unchecked(execution.connection, TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    if StructureRunControlRepo::new(&transaction)
        .snapshot(execution.owner)?
        .cancellation
        == Some(RunControlScope::Run)
    {
        execution.cancel.store(true, Ordering::Release);
    }
    let job = JobId(
        run.record
            .registration
            .job_id
            .clone()
            .ok_or(StructureRunControlError::JobBinding)?,
    );
    let jobs = JobRepo::new(&transaction);
    if !jobs.start(&job)? {
        let saved = jobs
            .find_by_id(&job)?
            .ok_or(StructureRunControlError::JobBinding)?;
        if saved.status != "running"
            && !(saved.status == "cancelling" && execution.cancel.load(Ordering::Acquire))
        {
            return Err(StructureRunControlError::JobBinding);
        }
    }
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(job)
}

pub fn publish(
    connection: &rusqlite::Connection,
    case_root: &Path,
    owner: &RunOwner,
    job: &JobId,
    state: RunState,
) -> Result<()> {
    let run = metadata::run(
        connection,
        &CaseId(owner.key.case_id.clone()),
        &owner.key.run_id,
    )?;
    if run.record.registration.owner != *owner
        || run.record.state != state
        || run.record.registration.job_id.as_deref() != Some(job.0.as_str())
        || !(state.is_terminal() || state == RunState::Interrupted)
    {
        return Err(StructureRunControlError::Unavailable);
    }
    publish_validated(connection, case_root, owner, job, state, &run)
}

fn publish_validated(
    connection: &rusqlite::Connection,
    case_root: &Path,
    owner: &RunOwner,
    job: &JobId,
    state: RunState,
    run: &ValidatedRun,
) -> Result<()> {
    let prepared =
        super::publication::prepare(connection, case_root, owner, state, &run.submission)?;
    publish_prepared(
        connection,
        case_root,
        owner,
        job,
        state,
        &run.submission,
        prepared,
    )
}

pub fn publish_terminal(
    connection: &rusqlite::Connection,
    case_root: &Path,
    owner: &RunOwner,
    job: &JobId,
    state: RunState,
    submission: &StructureSubmission,
) -> Result<()> {
    require_outcome(connection, owner, job, state)?;
    let prepared = super::publication::prepare_terminal(connection, owner, state, submission)?;
    publish_prepared(
        connection, case_root, owner, job, state, submission, prepared,
    )
}

fn publish_prepared(
    connection: &rusqlite::Connection,
    case_root: &Path,
    owner: &RunOwner,
    job: &JobId,
    state: RunState,
    submission: &StructureSubmission,
    prepared: super::publication::PreparedPublication,
) -> Result<()> {
    if prepared.already_published {
        return Ok(());
    }
    if submission.import_options.is_some() {
        crate::structure_import_service::publish_validated_import_outcome(
            connection,
            case_root,
            owner,
            state,
            submission,
            &prepared.report,
            &prepared.summary_sha256,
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
    let partial = state == RunState::Partial;
    jobs.publish_run_outcome(
        job,
        job_state(state),
        job_detail(state),
        0,
        0,
        failed,
        partial,
    )?;
    super::publication::mark_published(&transaction, owner, &prepared.summary_sha256)?;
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
    let record = StructureRunRepo::new(connection)
        .get(&owner.key)?
        .ok_or(StructureRunControlError::Unavailable)?;
    if record.registration.owner != *owner
        || record.state != state
        || metadata::job(connection, &record)? != *job
        || !(state.is_terminal() || state == RunState::Interrupted)
    {
        return Err(StructureRunControlError::Unavailable);
    }
    Ok(record)
}

fn interrupt_job_outcome(
    connection: &rusqlite::Connection,
    case_root: &Path,
    owner: &RunOwner,
    job: &JobId,
    run: &ValidatedRun,
) -> Result<RunState> {
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
        .map_err(persistence_sqlite::DbError::from)?;
    let record = StructureRunRepo::new(&transaction)
        .get(&owner.key)?
        .ok_or(StructureRunControlError::Unavailable)?;
    if record.registration.owner != *owner || metadata::job(&transaction, &record)? != *job {
        return Err(StructureRunControlError::Unavailable);
    }
    let state = if matches!(record.state, RunState::Queued | RunState::Running) {
        StructureRunRepo::new(&transaction).transition_in_transaction(
            owner,
            record.state,
            RunState::Interrupted,
        )?;
        RunState::Interrupted
    } else if record.state.is_terminal() || record.state == RunState::Interrupted {
        record.state
    } else {
        return Err(StructureRunControlError::Unavailable);
    };
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    publish_validated(connection, case_root, owner, job, state, run)?;
    Ok(state)
}

fn job_state(state: RunState) -> &'static str {
    match state {
        RunState::Succeeded | RunState::Partial => "completed",
        RunState::Cancelled => "cancelled",
        _ => "failed",
    }
}

fn job_detail(state: RunState) -> &'static str {
    match state {
        RunState::Succeeded | RunState::Partial => "Structure run completed",
        RunState::Cancelled => "Structure run cancelled",
        RunState::Interrupted => "Structure run interrupted",
        _ => "Structure run failed",
    }
}
