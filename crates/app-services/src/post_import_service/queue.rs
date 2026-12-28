use std::path::Path;

use domain::{structure::RunState, CaseId};
use persistence_sqlite::{
    repositories::{JobRepo, RunRecord, StructureRunRepo},
    CaseWriteSession,
};
use source_kernel::task_runtime::TaskPriority;

use super::submission::{enqueue, prepare};
use super::{ExecutableCapability, PostImportError, PostImportRuntime, RetryOutcome};

pub(super) fn family(case: &str, source: &str, kind: ExecutableCapability) -> String {
    format!(
        "{}{case}|{source}|{}",
        super::CAPABILITY_TASK_GROUP_PREFIX,
        kind.wire()
    )
}

pub(super) fn pending(
    runtime: &PostImportRuntime,
    connection: &mut CaseWriteSession,
    case: &CaseId,
    root: &Path,
) -> Result<usize, PostImportError> {
    let mut accepted = 0;
    let mut after = None;
    loop {
        let page = StructureRunRepo::new(&*connection).list_recoverable_processing_runs(
            &case.0,
            after.as_deref(),
            128,
        )?;
        if page.is_empty() {
            return Ok(accepted);
        }
        for mut run in page {
            after = Some(run.key().run_id.clone());
            let job = job_of(&run)?;
            if runtime.tasks.is_running(&job.0) {
                continue;
            }
            let job_interrupted = JobRepo::new(&*connection)
                .find_by_id(&job)?
                .ok_or(PostImportError::Interrupted)?
                .status
                == "failed";
            if run.state == RunState::Running || run.state == RunState::Queued && job_interrupted {
                connection.with_immediate_tx(|transaction| {
                    let runs = StructureRunRepo::new(transaction);
                    runs.transition_in_transaction(
                        &run.registration.owner,
                        run.state,
                        RunState::Interrupted,
                    )?;
                    let failed = runs.failed_target_count(&run.registration.owner)?;
                    JobRepo::new(transaction).publish_run_outcome(
                        &job,
                        RunState::Interrupted,
                        "Structure run interrupted",
                        0,
                        0,
                        failed,
                    )?;
                    Ok::<_, PostImportError>(())
                })?;
                run = StructureRunRepo::new(&*connection)
                    .get(run.key())?
                    .ok_or(PostImportError::Interrupted)?;
            }
            if run.state == RunState::Interrupted {
                publish_interrupted(connection, root, &run, &job)?;
                let work = super::lifecycle::Work::new(runtime, root, &run)?;
                let retried = connection.with_immediate_tx(|transaction| {
                    let latest = StructureRunRepo::new(transaction)
                        .find_processing_run(
                            &case.0,
                            &work.source,
                            work.kind.selection().profile_id(),
                            false,
                        )?
                        .ok_or(PostImportError::Interrupted)?;
                    if latest.registration.owner != run.registration.owner
                        || latest.state != RunState::Interrupted
                    {
                        return Ok::<_, PostImportError>(None);
                    }
                    prepare(
                        transaction,
                        root,
                        case,
                        &work.source,
                        work.kind,
                        Some(latest),
                    )
                    .map(Some)
                })?;
                let Some(retried) = retried else {
                    continue;
                };
                run = retried;
            }
            if enqueue(runtime, connection, root, run, TaskPriority::Background)? {
                accepted += 1;
            }
        }
    }
}

pub(super) fn retry(
    runtime: &PostImportRuntime,
    connection: &mut CaseWriteSession,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
    expected: Option<&domain::structure::SourceCaptureRef>,
) -> Result<RetryOutcome, PostImportError> {
    settle_previous_interruption(runtime, connection, case, root, source, kind)?;
    let (outcome, run) = connection.with_immediate_tx(|transaction| {
        if let Some(capture) = expected {
            if capture.source.case_id != case.0
                || capture.source.source_id != source
                || !persistence_sqlite::repositories::SourceRevisionRepo::new(transaction)
                    .is_ready_capture(capture)?
            {
                return Err(crate::search_service::SearchError::InputChanged.into());
            }
        }
        let runs = StructureRunRepo::new(transaction);
        let previous =
            runs.find_processing_run(&case.0, source, kind.selection().profile_id(), false)?;
        if previous.as_ref().is_some_and(|run| {
            matches!(run.state, RunState::Queued | RunState::Running)
                || run
                    .registration
                    .job_id
                    .as_ref()
                    .is_some_and(|job| runtime.tasks.is_running(job))
        }) {
            return Ok::<_, PostImportError>((RetryOutcome::AlreadyActive, None));
        }
        if runs.processing_queue_full(&case.0, 4)? {
            return Ok((RetryOutcome::Full, None));
        }
        let run = prepare(transaction, root, case, source, kind, previous)?;
        Ok((RetryOutcome::Accepted, Some(run)))
    })?;
    if let Some(run) = run {
        enqueue(runtime, connection, root, run, TaskPriority::Interactive)?;
    }
    Ok(outcome)
}

pub(super) fn request(
    runtime: &PostImportRuntime,
    connection: &mut CaseWriteSession,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
) -> Result<persistence_sqlite::repositories::RunRecord, PostImportError> {
    settle_previous_interruption(runtime, connection, case, root, source, kind)?;
    let run = connection.with_immediate_tx(|transaction| {
        let previous = StructureRunRepo::new(transaction).find_processing_run(
            &case.0,
            source,
            kind.selection().profile_id(),
            false,
        )?;
        match previous {
            Some(run)
                if matches!(run.state, RunState::Queued | RunState::Running)
                    || run
                        .registration
                        .job_id
                        .as_ref()
                        .is_some_and(|job| runtime.tasks.is_running(job)) =>
            {
                Ok(run)
            }
            previous => prepare(transaction, root, case, source, kind, previous),
        }
    })?;
    if run.state == RunState::Queued {
        enqueue(
            runtime,
            connection,
            root,
            run.clone(),
            TaskPriority::Interactive,
        )?;
    }
    Ok(run)
}

fn job_of(run: &RunRecord) -> Result<domain::JobId, PostImportError> {
    run.registration
        .job_id
        .clone()
        .map(domain::JobId)
        .ok_or(PostImportError::Interrupted)
}

fn settle_previous_interruption(
    runtime: &PostImportRuntime,
    connection: &mut CaseWriteSession,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
) -> Result<(), PostImportError> {
    let previous = StructureRunRepo::new(connection).find_processing_run(
        &case.0,
        source,
        kind.selection().profile_id(),
        false,
    )?;
    if let Some(run) = previous.filter(|run| run.state == RunState::Interrupted) {
        let job = job_of(&run)?;
        if !runtime.tasks.is_running(&job.0) {
            publish_interrupted(connection, root, &run, &job)?;
        }
    }
    Ok(())
}

fn publish_interrupted(
    connection: &mut CaseWriteSession,
    root: &Path,
    run: &RunRecord,
    job: &domain::JobId,
) -> Result<(), PostImportError> {
    structure_runtime::runs::publish_job_outcome(
        connection,
        root,
        &run.registration.owner,
        job,
        RunState::Interrupted,
    )?;
    Ok(())
}
