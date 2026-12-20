use std::path::Path;

use domain::{structure::RunState, CaseId};
use persistence_sqlite::repositories::StructureRunRepo;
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
    case: &CaseId,
    root: &Path,
) -> Result<usize, PostImportError> {
    let mut connection = source_kernel::source_db::open_existing_case_db(
        &source_kernel::source_db::case_db_path(root),
    )?;
    let mut accepted = 0;
    let mut after = None;
    loop {
        let page = StructureRunRepo::new(&connection).list_recoverable_processing_runs(
            &case.0,
            after.as_deref(),
            128,
        )?;
        if page.is_empty() {
            return Ok(accepted);
        }
        for mut run in page {
            after = Some(run.key().run_id.clone());
            let job = run
                .registration
                .job_id
                .as_ref()
                .ok_or(PostImportError::Interrupted)?;
            if runtime.tasks.is_running(job) {
                continue;
            }
            let job_interrupted = persistence_sqlite::repositories::JobRepo::new(&connection)
                .find_by_id(&domain::JobId(job.clone()))?
                .ok_or(PostImportError::Interrupted)?
                .status
                == "failed";
            if run.state == RunState::Running || run.state == RunState::Queued && job_interrupted {
                StructureRunRepo::new(&connection).transition(
                    &run.registration.owner,
                    run.state,
                    RunState::Interrupted,
                )?;
                structure_runtime::runs::publish_job_outcome(
                    &mut connection,
                    root,
                    &run.registration.owner,
                    &domain::JobId(job.clone()),
                    RunState::Interrupted,
                )?;
                run = StructureRunRepo::new(&connection)
                    .get(run.key())?
                    .ok_or(PostImportError::Interrupted)?;
            }
            if run.state == RunState::Interrupted {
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
                    if latest.key() != run.key() || latest.state != RunState::Interrupted {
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
            if enqueue(
                runtime,
                &mut connection,
                root,
                run,
                TaskPriority::Background,
            )? {
                accepted += 1;
            }
        }
    }
}

pub(super) fn retry(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
) -> Result<RetryOutcome, PostImportError> {
    let mut connection = source_kernel::source_db::open_existing_case_db(
        &source_kernel::source_db::case_db_path(root),
    )?;
    let (outcome, run) = connection.with_immediate_tx(|transaction| {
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
        enqueue(
            runtime,
            &mut connection,
            root,
            run,
            TaskPriority::Interactive,
        )?;
    }
    Ok(outcome)
}

pub(super) fn request(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
) -> Result<persistence_sqlite::repositories::RunRecord, PostImportError> {
    let mut connection = source_kernel::source_db::open_existing_case_db(
        &source_kernel::source_db::case_db_path(root),
    )?;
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
            &mut connection,
            root,
            run.clone(),
            TaskPriority::Interactive,
        )?;
    }
    Ok(run)
}
