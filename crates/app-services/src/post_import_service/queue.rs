use std::{path::Path, sync::atomic::AtomicBool};

use domain::{structure::RunState, CaseId};
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use source_kernel::task_runtime::TaskPriority;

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
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    let runs = StructureRunRepo::new(&connection);
    let mut accepted = 0;
    let mut after = None;
    loop {
        let page = runs.list_recoverable_processing_runs(&case.0, after.as_deref(), 128)?;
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
            let job_interrupted =
                persistence_sqlite::repositories::job_repo::JobRepo::new(&connection)
                    .find_by_id(&domain::JobId(job.clone()))?
                    .ok_or(PostImportError::Interrupted)?
                    .status
                    == "failed";
            if run.state == RunState::Running || run.state == RunState::Queued && job_interrupted {
                runs.transition(&run.registration.owner, run.state, RunState::Interrupted)?;
                structure_runtime::structure_run_control_service::publish_job_outcome(
                    &connection,
                    root,
                    &run.registration.owner,
                    &domain::JobId(job.clone()),
                    RunState::Interrupted,
                )?;
                run = runs.get(run.key())?.ok_or(PostImportError::Interrupted)?;
            }
            if run.state == RunState::Interrupted {
                let work = super::lifecycle::Work::new(runtime, root, &run)?;
                let transaction = rusqlite::Transaction::new_unchecked(
                    &connection,
                    rusqlite::TransactionBehavior::Immediate,
                )
                .map_err(persistence_sqlite::DbError::from)?;
                let latest = StructureRunRepo::new(&transaction)
                    .find_processing_run(
                        &case.0,
                        &work.source,
                        work.kind.selection().profile_id(),
                        false,
                    )?
                    .ok_or(PostImportError::Interrupted)?;
                if latest.key() != run.key() || latest.state != RunState::Interrupted {
                    continue;
                }
                run = super::submission::prepare(
                    &transaction,
                    root,
                    case,
                    &work.source,
                    work.kind,
                    Some(latest),
                )?;
                transaction
                    .commit()
                    .map_err(persistence_sqlite::DbError::from)?;
            }
            if super::submission::enqueue(runtime, root, run, TaskPriority::Background)? {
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
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    let transaction =
        rusqlite::Transaction::new_unchecked(&connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let runs = StructureRunRepo::new(&transaction);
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
        return Ok(RetryOutcome::AlreadyActive);
    }
    if runs.processing_queue_full(&case.0, 4)? {
        return Ok(RetryOutcome::Full);
    }
    let run = super::submission::prepare(&transaction, root, case, source, kind, previous)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    super::submission::enqueue(runtime, root, run, TaskPriority::Interactive)?;
    Ok(RetryOutcome::Accepted)
}

pub(super) fn request_and_wait(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
    cancel: &AtomicBool,
) -> Result<(), PostImportError> {
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    let transaction =
        rusqlite::Transaction::new_unchecked(&connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let runs = StructureRunRepo::new(&transaction);
    let previous =
        runs.find_processing_run(&case.0, source, kind.selection().profile_id(), false)?;
    let run = match previous {
        Some(run)
            if matches!(run.state, RunState::Queued | RunState::Running)
                || run
                    .registration
                    .job_id
                    .as_ref()
                    .is_some_and(|job| runtime.tasks.is_running(job)) =>
        {
            run
        }
        previous => {
            if runs.processing_queue_full(&case.0, 4)? {
                return Err(PostImportError::QueueFull);
            }
            super::submission::prepare(&transaction, root, case, source, kind, previous)?
        }
    };
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    if run.state == RunState::Queued {
        super::submission::enqueue(runtime, root, run.clone(), TaskPriority::Interactive)?;
    }
    super::waiting::wait(runtime, root, &run, cancel)
}
