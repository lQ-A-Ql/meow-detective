use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{structure::RunState, CaseId, DataSourceId, JobId};
use persistence_sqlite::repositories::{
    job_repo::JobRepo,
    source_capability_repo::{SourceCapabilityRepo, SourceCapabilityRow},
    structure_run_repo::{RunRecord, StructureRunRepo},
};
use source_kernel::task_runtime::{TaskPriority, TaskScope};

use structure_runtime::structure_import_service::{
    submit_structure_processing, StructureProcessingRequest,
};

use super::{queue, worker, ExecutableCapability, PostImportError, PostImportRuntime};

pub(super) fn enqueue(
    runtime: &PostImportRuntime,
    root: &Path,
    row: SourceCapabilityRow,
    priority: TaskPriority,
) -> Result<bool, PostImportError> {
    let task = queue::task_id(&row)?;
    if runtime.tasks.is_running(&task) {
        return Ok(false);
    }
    let connection = source_kernel::connection::open_existing_case_db(&root.join("app.db"))?;
    let current = SourceCapabilityRepo::new(&connection)
        .get(&row.case_id, &row.data_source_id, &row.capability)?
        .ok_or(PostImportError::Interrupted)?;
    if current.revision != row.revision || !matches!(current.state.as_str(), "pending" | "queued") {
        return Ok(false);
    }
    let kind =
        ExecutableCapability::parse(&row.capability).ok_or(PostImportError::ExecutionFailed)?;
    let run = prepare(&connection, root, &row, kind)?;
    let work = worker::Work {
        runtime: runtime.clone(),
        row: row.clone(),
        root: root.to_path_buf(),
        job: JobId(
            run.registration
                .job_id
                .ok_or(PostImportError::Interrupted)?,
        ),
        owner: run.registration.owner,
    };
    match run.state {
        RunState::Queued => {}
        RunState::Running => return Err(PostImportError::AlreadyActive),
        state => {
            structure_runtime::structure_import_service::publish_import_outcome(
                &connection,
                root,
                &work.owner,
                state,
            )?;
            super::result::publish(&connection, &work, state)?;
            return Ok(false);
        }
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let owner = work.owner.clone();
    if let Err(error) = runtime.tasks.spawn_scoped_parallel(
        task,
        TaskScope::data_source(
            &row.case_id,
            &row.data_source_id,
            queue::family(&row.case_id, &row.data_source_id, kind),
        ),
        priority,
        cancel,
        move || worker::run(work, worker_cancel).map_err(|error| error.to_string()),
    ) {
        StructureRunRepo::new(&connection).transition(
            &owner,
            RunState::Queued,
            RunState::Failed,
        )?;
        structure_runtime::structure_import_service::publish_import_outcome(
            &connection,
            root,
            &owner,
            RunState::Failed,
        )?;
        super::cancellation::cancel_row(&connection, &row)?;
        return Err(error.into());
    }
    Ok(true)
}

fn prepare(
    connection: &rusqlite::Connection,
    root: &Path,
    row: &SourceCapabilityRow,
    kind: ExecutableCapability,
) -> Result<RunRecord, PostImportError> {
    let key = queue::request_key(row);
    if let Some(run) = StructureRunRepo::new(connection).find_by_client_key(&row.case_id, &key)? {
        return Ok(run);
    }
    let jobs = JobRepo::new(connection);
    let job = jobs.create(&row.case_id, "Source processing")?;
    match submit_structure_processing(StructureProcessingRequest {
        connection,
        case_root: root,
        case_id: &CaseId(row.case_id.clone()),
        source_id: &DataSourceId(row.data_source_id.clone()),
        job_id: &job,
        request_key: &key,
        selection: kind.selection(),
        max_analysis_workers: None,
    }) {
        Ok(run) => Ok(run.run),
        Err(error) => {
            jobs.fail(&job, "Source processing could not be prepared")?;
            super::cancellation::cancel_row(connection, row)?;
            Err(error.into())
        }
    }
}
