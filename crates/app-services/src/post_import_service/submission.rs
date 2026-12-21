use std::path::Path;

use domain::{
    structure::{RunOwner, RunState, StructureInputRef, StructureSubmission},
    CaseId,
};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseWriteSession;
use source_kernel::task_runtime::{TaskPriority, TaskScope};
use structure_runtime::runs::schedule_owned_run;
use structure_runtime::runs::OwnedRunSchedule;
use structure_runtime::runs::RunTaskDispatch;

use structure_runtime::intake::submit_structure_processing_in_transaction;
use structure_runtime::intake::StructureProcessingRequest;

use super::{lifecycle, queue, ExecutableCapability, PostImportError, PostImportRuntime};

pub(super) fn enqueue(
    runtime: &PostImportRuntime,
    connection: &mut CaseWriteSession,
    root: &Path,
    run: RunRecord,
    priority: TaskPriority,
) -> Result<bool, PostImportError> {
    let work = lifecycle::Work::new(runtime, root, &run)?;
    if runtime.tasks.is_running(&work.job.0) {
        return Ok(false);
    }
    if run.state != RunState::Queued {
        return Err(PostImportError::AlreadyActive);
    }
    Ok(schedule_owned_run(
        &runtime.tasks,
        OwnedRunSchedule {
            connection,
            case_root: root,
            owner: &work.owner,
            job: &work.job,
            capabilities: lifecycle::capabilities(runtime, root, &run)?,
            dispatch: RunTaskDispatch::Queued {
                scope: TaskScope::data_source(
                    &work.owner.key.case_id,
                    &work.source,
                    queue::family(&work.owner.key.case_id, &work.source, work.kind),
                ),
                priority,
            },
        },
    )?
    .registered)
}

pub(super) fn prepare(
    connection: &mut persistence_sqlite::CaseWriteTx<'_>,
    root: &Path,
    case: &CaseId,
    source: &str,
    kind: ExecutableCapability,
    previous: Option<RunRecord>,
) -> Result<RunRecord, PostImportError> {
    if let Some(run) = previous {
        if run.state == RunState::Interrupted
            && !persistence_sqlite::repositories::StructureLifecycleRepo::new(connection)
                .get_publication(&run.registration.owner)?
                .is_some_and(|receipt| receipt.status == "published")
        {
            return Err(PostImportError::Interrupted);
        }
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
    let (revision, content) = SourceRevisionRepo::new(connection).current(&case.0, source)?;
    let capture = domain::structure::SourceCaptureRef::new(revision, content.acquisition_id)
        .map_err(|_| PostImportError::Interrupted)?;
    let job = jobs.create(&case.0, "Source processing")?;
    let key = format!("source-processing:{}", uuid::Uuid::new_v4());
    let created = submit_structure_processing_in_transaction(StructureProcessingRequest {
        connection,
        case_root: root,
        capture: &capture,
        job_id: &job,
        request_key: &key,
        selection: kind.selection(),
        max_analysis_workers: None,
    })?;
    Ok(created.run)
}

pub(super) fn retry_attempt(
    connection: &mut persistence_sqlite::CaseWriteTx<'_>,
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
