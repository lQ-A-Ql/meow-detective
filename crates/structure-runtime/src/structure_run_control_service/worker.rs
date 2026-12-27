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
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};

use crate::structure_runtime::{
    RunTaskCompletion, RunTaskEvent, RunTaskPhase, RuntimeCapabilityPort,
};

use crate::structure_run_service::{execute_validated_run, StructureRunExecution, ValidatedRun};
use import_core::pipeline::{
    acquire_import_group_slot, ImportAdmission, ImportGroupGateError, ImportGroupLease,
    ImportInputs,
};

use super::{metadata, Result, StructureRunControlError};

pub(super) struct ScheduledRun {
    pub database: PathBuf,
    pub case_root: PathBuf,
    pub case_id: CaseId,
    pub owner: RunOwner,
    pub capabilities: Arc<dyn RuntimeCapabilityPort>,
    pub cancellation: source_kernel::task_runtime::TaskCancellationScope,
}

pub(super) fn execute(
    job: ScheduledRun,
    cancel: Arc<AtomicBool>,
    scheduled: Option<(ImportInputs, ImportAdmission)>,
) -> Result<()> {
    let mut connection = CaseWriteSession::open_existing(&job.database)?;
    let mut run = metadata::run(&connection, &job.case_id, &job.owner.key.run_id)?;
    if run.record.registration.owner != job.owner {
        return Err(StructureRunControlError::Unavailable);
    }
    run.cancellation = Some(job.cancellation);
    run_and_publish(
        StructureRunExecution {
            connection: &mut connection,
            case_root: &job.case_root,
            active_case_id: &job.case_id,
            owner: &job.owner,
            cancel: &cancel,
            capabilities: job.capabilities.as_ref(),
        },
        &run,
        scheduled,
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
    run_and_publish(execution, run, None, started)
}

fn run_and_publish(
    execution: StructureRunExecution<'_>,
    run: &ValidatedRun,
    scheduled: Option<(ImportInputs, ImportAdmission)>,
    started: impl FnOnce(),
) -> Result<RunState> {
    let StructureRunExecution {
        connection,
        case_root: root,
        active_case_id,
        owner,
        cancel,
        capabilities,
    } = execution;
    let job = metadata::job(connection, &run.record)?;
    if run.record.registration.owner == *owner
        && super::queued_cancellation::settle_live(
            connection,
            cancel.load(Ordering::Acquire),
            capabilities,
            RunTaskCompletion {
                case_root: root,
                owner,
                job: &job,
                cancel,
                state: RunState::Cancelled,
            },
        )?
    {
        return Ok(RunState::Cancelled);
    }
    let observed = crate::structure_run_event_service::observe_structure_run(
        root,
        active_case_id,
        owner,
        capabilities.processing_progress(),
        || {
            execute_observed_and_publish(
                StructureRunExecution {
                    connection: &mut *connection,
                    case_root: root,
                    active_case_id,
                    owner,
                    cancel,
                    capabilities,
                },
                run,
                scheduled,
                started,
            )
        },
    );
    let outcome = observed
        .map_err(StructureRunControlError::from)
        .and_then(|result| result);
    let outcome = match outcome {
        Ok(state) => Ok(state),
        Err(StructureRunControlError::Recovery(failure)) => {
            super::recovery_failure::record(connection, owner, &failure)?;
            Err(StructureRunControlError::Recovery(failure))
        }
        Err(error) => {
            if let Some(failure) = super::recovery_errors::publication(&error) {
                super::recovery_failure::record(connection, owner, &failure)?;
                Err(StructureRunControlError::Recovery(failure))
            } else {
                interrupt_job_outcome(connection, root, owner, &job, run)?;
                Err(error)
            }
        }
    };
    let record = StructureRunRepo::new(connection)
        .get(&owner.key)?
        .ok_or(StructureRunControlError::Unavailable)?;
    if record.registration.owner != *owner {
        return Err(StructureRunControlError::Unavailable);
    }
    capabilities.finish_run_task(
        connection,
        RunTaskCompletion {
            case_root: root,
            owner,
            job: &job,
            cancel,
            state: record.state,
        },
    )?;
    outcome
}

fn execute_observed_and_publish(
    execution: StructureRunExecution<'_>,
    run: &ValidatedRun,
    scheduled: Option<(ImportInputs, ImportAdmission)>,
    started: impl FnOnce(),
) -> Result<RunState> {
    let StructureRunExecution {
        connection,
        case_root: root,
        active_case_id,
        owner,
        cancel,
        capabilities,
    } = execution;
    run.require_queued(owner)
        .map_err(|_| StructureRunControlError::Unavailable)?;
    if super::queued_cancellation::settle(connection, owner, cancel.load(Ordering::Acquire))? {
        return Ok(RunState::Cancelled);
    }
    if let Err(error) =
        crate::structure_import_service::recover_run_manifest(connection, root, &owner.key)
    {
        if let crate::structure_import_service::StructureImportError::Manifest(failure) = error {
            if super::queued_cancellation::settle(
                connection,
                owner,
                cancel.load(Ordering::Acquire),
            )? {
                return Ok(RunState::Cancelled);
            }
            let failure = super::recovery_errors::manifest(failure);
            super::recovery_failure::record(connection, owner, &failure)?;
            return Err(StructureRunControlError::Recovery(failure));
        }
        return Err(error.into());
    }
    if cancel.load(Ordering::Acquire)
        || StructureRunControlRepo::new(connection)
            .snapshot(owner)?
            .cancellation
            == Some(RunControlScope::Run)
    {
        settle_queued(connection, root, owner, run, RunState::Cancelled)?;
        return Ok(RunState::Cancelled);
    }
    let group = match acquire_import_group(connection, root, owner, run, cancel, scheduled) {
        Ok(group) => group,
        Err(StructureRunControlError::Cancelled) => return Ok(RunState::Cancelled),
        Err(error) => return Err(error),
    };
    let job = begin_job(connection, owner, cancel, run)?;
    capabilities.run_task_event(RunTaskEvent {
        connection: connection.read(),
        case_root: root,
        owner,
        job: &job,
        cancel,
        phase: RunTaskPhase::Started,
    })?;
    started();
    match execute_validated_run(
        StructureRunExecution {
            connection: &mut *connection,
            case_root: root,
            active_case_id,
            owner,
            cancel,
            capabilities,
        },
        run,
    ) {
        Ok(state) => {
            let _publication = group.as_ref().map(ImportGroupLease::publication);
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
            Err(error.into())
        }
    }
}

fn acquire_import_group(
    connection: &mut CaseWriteSession,
    root: &Path,
    owner: &RunOwner,
    run: &ValidatedRun,
    cancel: &Arc<AtomicBool>,
    scheduled: Option<(ImportInputs, ImportAdmission)>,
) -> Result<Option<ImportGroupLease>> {
    if run.submission.import_options.is_none() {
        return Ok(None);
    }
    let admission = match scheduled {
        Some((inputs, admission)) => {
            if admission.is_ok() && !matches!(inputs, ImportInputs::Exclusive) {
                let current =
                    crate::structure_intake_service::import_inputs(connection, &run.submission)
                        .map_err(crate::structure_run_service::StructureRunServiceError::from)?;
                if inputs != current {
                    return Err(StructureRunControlError::Unavailable);
                }
            }
            admission
        }
        None => acquire_import_group_slot(&owner.key.case_id, cancel),
    };
    match admission {
        Ok(lease) => Ok(Some(lease)),
        Err(ImportGroupGateError::Cancelled) => {
            settle_queued(connection, root, owner, run, RunState::Cancelled)?;
            Err(StructureRunControlError::Cancelled)
        }
        Err(ImportGroupGateError::TimedOut) => {
            settle_queued(connection, root, owner, run, RunState::Interrupted)?;
            Err(StructureRunControlError::ImportAdmissionTimeout)
        }
    }
}

fn settle_queued(
    connection: &mut CaseWriteSession,
    root: &Path,
    owner: &RunOwner,
    run: &ValidatedRun,
    state: RunState,
) -> Result<()> {
    if state == RunState::Cancelled && super::queued_cancellation::settle(connection, owner, true)?
    {
        return Ok(());
    }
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

fn begin_job(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    cancel: &Arc<AtomicBool>,
    run: &ValidatedRun,
) -> Result<JobId> {
    connection.with_immediate_tx(|transaction| {
        if StructureRunControlRepo::new(transaction)
            .snapshot(owner)?
            .cancellation
            == Some(RunControlScope::Run)
        {
            cancel.store(true, Ordering::Release);
        }
        let job = JobId(
            run.record
                .registration
                .job_id
                .clone()
                .ok_or(StructureRunControlError::JobBinding)?,
        );
        let jobs = JobRepo::new(transaction);
        if !jobs.start(&job)? {
            let saved = jobs
                .find_by_id(&job)?
                .ok_or(StructureRunControlError::JobBinding)?;
            if saved.status != "running"
                && !(saved.status == "cancelling" && cancel.load(Ordering::Acquire))
            {
                return Err(StructureRunControlError::JobBinding);
            }
        }
        Ok(job)
    })
}

pub fn publish(
    connection: &mut CaseWriteSession,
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
    connection: &mut CaseWriteSession,
    case_root: &Path,
    owner: &RunOwner,
    job: &JobId,
    state: RunState,
    run: &ValidatedRun,
) -> Result<()> {
    let prepared =
        super::publication::prepare(connection, case_root, owner, state, &run.submission)?;
    publish_prepared(connection, owner, job, state, &run.submission, prepared)
}

fn publish_prepared(
    connection: &mut CaseWriteSession,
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
            owner,
            state,
            submission,
            &prepared.report,
            &prepared.summary_sha256,
        )?;
        return Ok(());
    }
    connection.with_immediate_tx(|transaction| {
        require_outcome(transaction, owner, job, state)?;
        let failed = StructureRunRepo::new(transaction).failed_target_count(owner)?;
        let jobs = JobRepo::new(transaction);
        jobs.publish_run_outcome(job, state, job_detail(state), 0, 0, failed)?;
        super::publication::mark_published(transaction, owner, &prepared.summary_sha256)?;
        Ok(())
    })
}

fn require_outcome(
    connection: &(impl CaseReadAccess + ?Sized),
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
    connection: &mut CaseWriteSession,
    case_root: &Path,
    owner: &RunOwner,
    job: &JobId,
    run: &ValidatedRun,
) -> Result<RunState> {
    let state = connection.with_immediate_tx(|transaction| -> Result<RunState> {
        let record = StructureRunRepo::new(transaction)
            .get(&owner.key)?
            .ok_or(StructureRunControlError::Unavailable)?;
        if record.registration.owner != *owner || metadata::job(transaction, &record)? != *job {
            return Err(StructureRunControlError::Unavailable);
        }
        if matches!(record.state, RunState::Queued | RunState::Running) {
            StructureRunRepo::new(transaction).transition_in_transaction(
                owner,
                record.state,
                RunState::Interrupted,
            )?;
            Ok(RunState::Interrupted)
        } else if record.state.is_terminal() || record.state == RunState::Interrupted {
            Ok(record.state)
        } else {
            Err(StructureRunControlError::Unavailable)
        }
    })?;
    publish_validated(connection, case_root, owner, job, state, run)?;
    Ok(state)
}

fn job_detail(state: RunState) -> &'static str {
    match state {
        RunState::Succeeded | RunState::Partial => "Structure run completed",
        RunState::Cancelled => "Structure run cancelled",
        RunState::Interrupted => "Structure run interrupted",
        _ => "Structure run failed",
    }
}
