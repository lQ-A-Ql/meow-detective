use super::scheduler::{emit, CaseProjectionRuntime, CaseProjectionScheduleError, Requests};
use super::{CaseProjectionBuildReport, CaseProjectionError, CaseProjectionJobOutcome};
use crate::post_import_service::CAPABILITY_TASK_GROUP_PREFIX;
use import_core::pipeline::JobChange;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::CaseWriteSession;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};

pub(super) fn run(
    runtime: &CaseProjectionRuntime,
    case_id: &str,
    root: &Path,
    job: &domain::JobId,
    requests: &Mutex<Requests>,
    cancel: &AtomicBool,
) -> Result<(), CaseProjectionScheduleError> {
    let mut conn = source_kernel::source_db::open_existing_case_db(&root.join("app.db"))?;
    let repo = JobRepo::new(&conn);
    if !repo.start(job)? {
        return Ok(());
    }
    let result = (|| {
        emit(
            runtime,
            case_id,
            &job.0,
            JobChange::Started("Building case projections".into()),
        )?;
        build_latest(runtime, &mut conn, case_id, root, job, requests, cancel)
    })();
    match super::finish_case_projection_job(&conn, job, result)? {
        CaseProjectionJobOutcome::Completed(detail) => {
            emit(runtime, case_id, &job.0, JobChange::Completed(detail))?;
            Ok(())
        }
        CaseProjectionJobOutcome::Cancelled => {
            emit(
                runtime,
                case_id,
                &job.0,
                JobChange::Cancelled("Case projection build cancelled".into()),
            )?;
            Err(
                std::io::Error::new(std::io::ErrorKind::Interrupted, "case projection cancelled")
                    .into(),
            )
        }
        CaseProjectionJobOutcome::Failed(detail) => {
            emit(runtime, case_id, &job.0, JobChange::Failed(detail))?;
            Err(std::io::Error::other("case projection build failed").into())
        }
    }
}

fn build_latest(
    runtime: &CaseProjectionRuntime,
    conn: &mut CaseWriteSession,
    case_id: &str,
    root: &Path,
    job: &domain::JobId,
    requests: &Mutex<Requests>,
    cancel: &AtomicBool,
) -> Result<CaseProjectionBuildReport, CaseProjectionError> {
    let mut retried_changed_inputs = false;
    loop {
        if let Err(error) =
            runtime
                .tasks
                .wait_for_group_prefix(case_id, CAPABILITY_TASK_GROUP_PREFIX, cancel)
        {
            if cancel.load(Ordering::Acquire) {
                return Err(CaseProjectionError::Cancelled);
            }
            return Err(error.into());
        }
        let epoch = requests
            .lock()
            .map_err(|error| std::io::Error::other(error.to_string()))?
            .epoch;
        let _budget = source_kernel::resources::global_pool()
            .acquire_blocking(
                source_kernel::resources::Resources {
                    bytes: 384 * source_kernel::resources::MIB,
                    workers: 1,
                    cpu: 1,
                    ..Default::default()
                },
                cancel,
            )
            .map_err(|error| {
                if matches!(error, source_kernel::resources::ResourceError::Cancelled) {
                    CaseProjectionError::Cancelled
                } else {
                    CaseProjectionError::Runtime(error.into_io())
                }
            })?;
        let result = super::rebuild_case_projections(conn, root, case_id, cancel);
        let mut state = requests
            .lock()
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        let newer_request = state.epoch != epoch;
        if newer_request
            && (result.is_ok() || matches!(result, Err(CaseProjectionError::InputsChanged)))
        {
            retried_changed_inputs = false;
            continue;
        }
        if matches!(result, Err(CaseProjectionError::InputsChanged)) && !retried_changed_inputs {
            retried_changed_inputs = true;
            continue;
        }
        if state.active_job.as_deref() == Some(&job.0) {
            state.active_job = None;
        }
        return result;
    }
}
