use import_core::pipeline::publish_application_event;
use import_core::pipeline::ApplicationEvent;
use import_core::pipeline::ApplicationEventSink;
use import_core::pipeline::JobChange;
use persistence_sqlite::{repositories::JobRepo, CaseWriteSession};
use source_kernel::task_runtime::{TaskManager, TaskRegistrationError, TaskScope};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc, Mutex, OnceLock, Weak},
};

const JOB_KIND: &str = "Case projections";

#[derive(Clone)]
pub struct CaseProjectionRuntime {
    pub tasks: Arc<TaskManager>,
    pub events: Option<Arc<dyn ApplicationEventSink>>,
}

#[derive(Debug, thiserror::Error)]
pub enum CaseProjectionScheduleError {
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Runtime(#[from] std::io::Error),
    #[error(transparent)]
    Registration(#[from] TaskRegistrationError),
    #[error(transparent)]
    Job(#[from] crate::job_service::JobServiceError),
}

impl domain::error::ServiceErrorCategory for CaseProjectionScheduleError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Database(_) | Self::Runtime(_) => domain::error::ErrorCategory::Io,
            Self::Registration(_) => domain::error::ErrorCategory::Internal,
            Self::Job(error) => error.category(),
        }
    }
}

#[derive(Default)]
pub(super) struct Requests {
    pub(super) epoch: u64,
    pub(super) active_job: Option<String>,
}

type RequestMap = Mutex<HashMap<(String, PathBuf), Weak<Mutex<Requests>>>>;

pub fn recover_pending_case_projections(
    runtime: &CaseProjectionRuntime,
    connection: &CaseWriteSession,
    case_id: &str,
    root: &Path,
) -> Result<Option<String>, CaseProjectionScheduleError> {
    let pending = persistence_sqlite::repositories::StructureLifecycleRepo::new(connection)
        .list_pending_followups(case_id)?;
    if pending.is_empty()
        && super::followups::source_requests(connection, root, case_id)?.is_empty()
    {
        return Ok(None);
    }
    schedule_on(runtime, connection, case_id, root)
}

pub fn schedule_case_projection(
    runtime: &CaseProjectionRuntime,
    case_id: &str,
    root: &Path,
) -> Result<Option<String>, CaseProjectionScheduleError> {
    let connection =
        CaseWriteSession::open_existing(&source_kernel::source_db::case_db_path(root))?;
    schedule_on(runtime, &connection, case_id, root)
}

fn schedule_on(
    runtime: &CaseProjectionRuntime,
    connection: &CaseWriteSession,
    case_id: &str,
    root: &Path,
) -> Result<Option<String>, CaseProjectionScheduleError> {
    let requests = requests_for(case_id, root)?;
    let repo = JobRepo::new(connection);
    let job = {
        let mut state = requests
            .lock()
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        state.epoch = state
            .epoch
            .checked_add(1)
            .ok_or_else(|| std::io::Error::other("case projection epoch overflow"))?;
        if state.active_job.is_some() {
            return Ok(None);
        }
        let job = repo.create(case_id, JOB_KIND)?;
        repo.update_progress(&job, 1, "Queued case projection build")?;
        state.active_job = Some(job.0.clone());
        job
    };
    let worker_runtime = runtime.clone();
    let worker_requests = Arc::clone(&requests);
    let worker_case = case_id.to_owned();
    let worker_root = root.to_owned();
    let worker_job = job.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let registration = runtime.tasks.spawn_scoped(
        job.0.clone(),
        TaskScope::case(
            case_id,
            format!("{}{case_id}", super::CASE_PROJECTION_TASK_GROUP_PREFIX),
        ),
        cancel,
        move || {
            let result = super::worker::run(
                &worker_runtime,
                &worker_case,
                &worker_root,
                &worker_job,
                &worker_requests,
                &worker_cancel,
            );
            let release = release_request(&worker_requests, &worker_job.0);
            result
                .and(release.map_err(Into::into))
                .map_err(|error| error.to_string())
        },
    );
    if let Err(error) = registration {
        release_request(&requests, &job.0)?;
        repo.fail(&job, "Case projection task could not start")?;
        return Err(error.into());
    }
    emit(
        runtime,
        case_id,
        &job.0,
        JobChange::Created(JOB_KIND.into()),
    )?;
    Ok(Some(job.0))
}

fn requests_for(case_id: &str, root: &Path) -> std::io::Result<Arc<Mutex<Requests>>> {
    static REQUESTS: OnceLock<RequestMap> = OnceLock::new();
    let key = (case_id.to_owned(), std::fs::canonicalize(root)?);
    let mut states = REQUESTS
        .get_or_init(Mutex::default)
        .lock()
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    states.retain(|_, state| state.strong_count() > 0);
    if let Some(state) = states.get(&key).and_then(Weak::upgrade) {
        return Ok(state);
    }
    let state = Arc::new(Mutex::new(Requests::default()));
    states.insert(key, Arc::downgrade(&state));
    Ok(state)
}

fn release_request(requests: &Mutex<Requests>, job_id: &str) -> std::io::Result<()> {
    let mut state = requests
        .lock()
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    if state.active_job.as_deref() == Some(job_id) {
        state.active_job = None;
    }
    Ok(())
}

pub(super) fn emit(
    runtime: &CaseProjectionRuntime,
    case_id: &str,
    job_id: &str,
    change: JobChange,
) -> std::io::Result<()> {
    publish_application_event(
        runtime.events.as_deref(),
        ApplicationEvent::Job {
            case_id: case_id.into(),
            job_id: job_id.into(),
            change,
        },
    )
}
