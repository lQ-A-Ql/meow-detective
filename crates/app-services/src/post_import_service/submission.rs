use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{
    structure::{RunOwner, RunState, StructureInputRef, StructureSubmission},
    CaseId, DataSourceId,
};
use persistence_sqlite::repositories::{
    job_repo::JobRepo,
    source_revision_repo::SourceRevisionRepo,
    structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
    structure_run_repo::{RunRecord, StructureRunRepo},
};
use source_kernel::task_runtime::{TaskPriority, TaskRegistrationError, TaskScope};

use structure_runtime::structure_import_service::{
    submit_structure_processing, StructureProcessingRequest,
};

use super::{queue, worker, ExecutableCapability, PostImportError, PostImportRuntime};

pub(super) fn enqueue(
    runtime: &PostImportRuntime,
    root: &Path,
    run: RunRecord,
    priority: TaskPriority,
) -> Result<bool, PostImportError> {
    let work = worker::Work::new(runtime, root, &run)?;
    if runtime.tasks.is_running(&work.job.0) {
        return Ok(false);
    }
    if run.state != RunState::Queued {
        return Err(PostImportError::AlreadyActive);
    }
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    super::result::active(&connection, &work)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let owner = work.owner.clone();
    let job = work.job.clone();
    match runtime.tasks.spawn_scoped_parallel(
        job.0.clone(),
        TaskScope::data_source(
            &owner.key.case_id,
            &work.source,
            queue::family(&owner.key.case_id, &work.source, work.kind),
        ),
        priority,
        cancel,
        move || worker::run(work, worker_cancel).map_err(|error| error.to_string()),
    ) {
        Ok(()) => Ok(true),
        Err(TaskRegistrationError::DuplicateTaskId(_)) => Ok(false),
        Err(error) => {
            structure_runtime::structure_run_control_service::registration_failed(
                &connection,
                &owner,
                &job,
            )?;
            let failed = StructureRunRepo::new(&connection)
                .get(&owner.key)?
                .ok_or(PostImportError::Interrupted)?;
            super::result::publish(
                &connection,
                &worker::Work::new(runtime, root, &failed)?,
                failed.state,
            )?;
            Err(error.into())
        }
    }
}

pub(super) fn prepare(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source: &str,
    kind: ExecutableCapability,
    previous: Option<RunRecord>,
) -> Result<RunRecord, PostImportError> {
    if let Some(run) = previous {
        if run.state.allows_retry() {
            let submission: StructureSubmission =
                serde_json::from_value(run.registration.request.payload.clone())?;
            let (current, content) =
                SourceRevisionRepo::new(connection).current(&case.0, source)?;
            if matches!(
                submission.inputs.as_slice(),
                [StructureInputRef::Registered { capture }]
                    if capture.source == current && capture.acquisition_id == content.acquisition_id
            ) {
                return retry_attempt(connection, &run);
            }
        }
        if matches!(run.state, RunState::Queued | RunState::Running) {
            return Ok(run);
        }
    }
    let jobs = JobRepo::new(connection);
    let job = jobs.create(&case.0, "Source processing")?;
    let key = format!("source-processing:{}", uuid::Uuid::new_v4());
    let created = submit_structure_processing(StructureProcessingRequest {
        connection,
        case_root: root,
        case_id: case,
        source_id: &DataSourceId(source.into()),
        job_id: &job,
        request_key: &key,
        selection: kind.selection(),
        max_analysis_workers: None,
    })?;
    Ok(created.run)
}

pub(super) fn retry_attempt(
    connection: &rusqlite::Connection,
    run: &RunRecord,
) -> Result<RunRecord, PostImportError> {
    let previous = &run.registration.owner;
    let next = RunOwner {
        key: previous.key.clone(),
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    StructureRunControlRepo::new(connection).retry_in_transaction(
        previous,
        run.state,
        &next,
        &RunControlScope::Run,
        &format!("source-processing-retry:{}", next.attempt_id),
    )?;
    StructureRunRepo::new(connection)
        .get(&next.key)?
        .ok_or(PostImportError::Interrupted)
}
