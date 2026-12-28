mod operations;
mod runtime;
mod worker;

pub(crate) use runtime::TaskRuntime;

use crate::job_admission::{Admission, Kind, Origin};
use app_services::cases::CaseReadAccess;
use app_services::tasks as evidence_tasks;
use domain::evidence_task::{EvidenceTask, EvidenceTaskRequest};
use std::sync::Arc;
use tauri::AppHandle;
use transport::CommandError;

use crate::state::ActiveCaseSnapshot;
use crate::state::AppState;
use crate::state::TaskScope;

pub(crate) fn start(
    state: AppState,
    app: AppHandle,
    active: ActiveCaseSnapshot,
    request: EvidenceTaskRequest,
) -> Result<EvidenceTask, CommandError> {
    let case = domain::CaseId(active.case_id.clone());
    request
        .validate(&case.0)
        .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    let mut connection = app_services::cases::open_existing_case_db(&active.db_path())
        .map_err(CommandError::from_typed_service_error)?;
    let registry = registry_input(&state, &connection, &active, &request)?;
    let plan = evidence_tasks::plan(&mut connection, &active.case_root, &case, request, registry)
        .map_err(CommandError::from_typed_service_error)?;
    launch(state, app, active, plan, connection)
}

fn registry_input(
    state: &AppState,
    connection: &(impl CaseReadAccess + ?Sized),
    active: &ActiveCaseSnapshot,
    request: &EvidenceTaskRequest,
) -> Result<Option<evidence_tasks::PreparedRegistryInput>, CommandError> {
    let EvidenceTaskRequest::RegistrySearch(request) = request else {
        return Ok(None);
    };
    let context = app_services::analysis::RegistryBrowserContext {
        case_conn: connection.read(),
        case_root: &active.case_root,
        case_id: &active.meta.id,
        bitlocker: state.bitlocker_runtime(),
        preview: state.preview_runtime(),
    };
    let (session, scope) = app_services::analysis::task_input_for_session(
        state.registry_browser(),
        &context,
        &request.session_id,
    )
    .map_err(CommandError::from_typed_service_error)?;
    if session.file_ref != request.file_ref {
        return Err(CommandError::security(
            "Registry task source differs from its session",
        ));
    }
    evidence_tasks::PreparedRegistryInput::new(session, scope)
        .map(Some)
        .map_err(CommandError::from_typed_service_error)
}

pub(crate) fn launch(
    state: AppState,
    app: AppHandle,
    active: ActiveCaseSnapshot,
    plan: evidence_tasks::EvidenceTaskPlan,
    mut connection: app_services::cases::CaseWriteSession,
) -> Result<EvidenceTask, CommandError> {
    launch_with_origin(
        (&state).into(),
        app,
        active,
        plan,
        &mut connection,
        Origin::Desktop,
    )
}

pub(crate) fn launch_with_origin(
    runtime: TaskRuntime,
    app: AppHandle,
    active: ActiveCaseSnapshot,
    plan: evidence_tasks::EvidenceTaskPlan,
    connection: &mut app_services::cases::CaseWriteSession,
    origin: Origin,
) -> Result<EvidenceTask, CommandError> {
    launch_worker(runtime, app, active, plan, connection, origin, worker::run)
}

fn launch_worker(
    runtime: TaskRuntime,
    app: AppHandle,
    active: ActiveCaseSnapshot,
    plan: evidence_tasks::EvidenceTaskPlan,
    connection: &mut app_services::cases::CaseWriteSession,
    origin: Origin,
    run: impl FnOnce(
            Arc<worker::TaskContext>,
            Arc<std::sync::atomic::AtomicBool>,
            app_services::cases::CaseWriteSession,
        ) -> crate::state::TaskResult
        + Send
        + 'static,
) -> Result<EvidenceTask, CommandError> {
    let case = domain::CaseId(active.case_id.clone());
    if plan.task.case_id != active.case_id {
        return Err(CommandError::conflict(
            "Evidence task belongs to another case",
        ));
    }
    let db_path = active.db_path();
    let task = plan.task.clone();
    let current = |db: &app_services::cases::CaseWriteSession, task: EvidenceTask| {
        if origin != Origin::Direct {
            return Ok(task);
        }
        // An MCP caller waits for admission. Its original queued snapshot may
        // already have been superseded by execution, cancellation or reuse.
        evidence_tasks::get(db, &active.meta.id, &task.task_id).map_err(|error| {
            let mut error = CommandError::from_typed_service_error(error);
            error.details = Some(Box::new(serde_json::json!({"taskId":task.task_id})));
            error
        })
    };
    if !plan.launch || runtime.manager.is_running(&task.task_id) {
        return current(connection, task);
    }
    let admission = Admission {
        case: case.clone(),
        job: domain::JobId(task.task_id.clone()),
        kind: Kind::Evidence,
        events: Some(app.clone()),
        origin,
    };
    let worker_connection = plan
        .input
        .validate(&*connection, &active.case_root, &case, &plan.request)
        .map_err(CommandError::from_typed_service_error)
        .and_then(|()| crate::job_admission::open(&db_path))
        .map_err(|error| admission.reject(connection, error))?;
    let manager = runtime.manager;
    let source = &task.input.binding().capture().source;
    let scope = TaskScope::data_source(&active.case_id, &source.source_id, &task.task_id);
    crate::events::event_bridge::emit_job_created(&app, &case.0, &task.task_id, task.kind.as_str());
    let context = Arc::new(worker::TaskContext {
        _access: active._access.clone(),
        capabilities: runtime.capabilities,
        root: active.case_root.clone(),
        case,
        db_path,
        projections: crate::case_projection_jobs::runtime(
            &manager,
            &runtime.case_projections,
            &app,
        ),
        app,
        plan,
        registry: runtime.registry,
        bitlocker: runtime.bitlocker,
        preview: runtime.preview,
    });
    admission
        .spawn(&manager, scope, worker_connection, move |db, token| {
            run(context, token, db)
        })
        .map_err(|error| admission.reject(connection, error))?;
    current(connection, task)
}

pub(crate) fn cancel(
    state: &AppState,
    active: ActiveCaseSnapshot,
    id: &str,
) -> Result<EvidenceTask, CommandError> {
    let database = active.db_path();
    let _access = active._access;
    let case = &active.meta.id;
    let mut connection = app_services::cases::open_existing_case_db(&database)
        .map_err(CommandError::from_typed_service_error)?;
    cancel_in_case(state.task_manager(), &mut connection, case, id).map(|(task, _)| task)
}

pub(crate) fn cancel_in_case(
    manager: &crate::state::TaskManager,
    connection: &mut app_services::cases::CaseWriteSession,
    case: &domain::CaseId,
    id: &str,
) -> Result<(EvidenceTask, bool), CommandError> {
    let (task, changed) = evidence_tasks::request_cancel(connection, case, id)
        .map_err(CommandError::from_typed_service_error)?;
    if !task.state.is_terminal() {
        manager.cancel(id);
    }
    Ok((task, changed))
}

#[cfg(test)]
#[path = "../tests/unit/evidence_task_jobs/mod.rs"]
mod tests;
