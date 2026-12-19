mod operations;
mod worker;

use app_services::cases::CaseReadAccess;
use app_services::tasks as evidence_tasks;
use domain::evidence_task::{EvidenceTask, EvidenceTaskRequest};
use std::sync::{atomic::AtomicBool, Arc};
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
    let case = domain::CaseId(active.case_id.clone());
    if plan.task.case_id != active.case_id {
        return Err(CommandError::conflict(
            "Evidence task belongs to another case",
        ));
    }
    let db_path = active.db_path();
    let task = plan.task.clone();
    if !plan.launch || state.task_manager().is_running(&task.task_id) {
        return Ok(task);
    }
    let prepared = plan
        .input
        .validate(&connection, &active.case_root, &case, &plan.request)
        .map_err(CommandError::from_typed_service_error)
        .and_then(|()| {
            app_services::cases::open_existing_case_db(&db_path)
                .map_err(CommandError::from_typed_service_error)
        });
    let worker_connection = match prepared {
        Ok(session) => session,
        Err(error) => {
            evidence_tasks::fail_pending_dispatch(
                &mut connection,
                &case,
                &domain::JobId(task.task_id.clone()),
                &error.code,
            )
            .map_err(CommandError::from_typed_service_error)?;
            return Err(error);
        }
    };
    let token = Arc::new(AtomicBool::new(false));
    let worker_token = token.clone();
    let manager = state.task_manager().clone();
    let source = &task.input.binding().capture().source;
    let scope = TaskScope::data_source(&active.case_id, &source.source_id, &task.task_id);
    crate::events::event_bridge::emit_job_created(&app, &case.0, &task.task_id, task.kind.as_str());
    let context = Arc::new(worker::TaskContext {
        _access: active._access.clone(),
        capabilities: Arc::clone(state.structure_run_capabilities()),
        root: active.case_root.clone(),
        case,
        db_path,
        app,
        plan,
        registry: state.registry_browser().clone(),
        bitlocker: state.bitlocker_runtime().clone(),
        preview: state.preview_runtime().clone(),
    });
    let worker_context = context.clone();
    if let Err(error) = manager.spawn_scoped(task.task_id.clone(), scope, token, move || {
        worker::run(worker_context, worker_token, worker_connection)
    }) {
        if matches!(
            error,
            app_services::tasks::TaskRegistrationError::DuplicateTaskId(_)
        ) {
            return Ok(task);
        }
        let error = evidence_tasks::EvidenceTaskError::Registration(error);
        let result = Err(error);
        evidence_tasks::finish(
            &mut connection,
            &active.meta.id,
            &task.task_id,
            &context.plan.input,
            &result,
        )
        .map_err(CommandError::from_typed_service_error)?;
        return result
            .map(|_| task)
            .map_err(CommandError::from_typed_service_error);
    }
    Ok(task)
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
    cancel_in_case(state, &mut connection, case, id).map(|(task, _)| task)
}

pub(crate) fn cancel_in_case(
    state: &AppState,
    connection: &mut app_services::cases::CaseWriteSession,
    case: &domain::CaseId,
    id: &str,
) -> Result<(EvidenceTask, bool), CommandError> {
    let (task, changed) = evidence_tasks::request_cancel(connection, case, id)
        .map_err(CommandError::from_typed_service_error)?;
    if !task.state.is_terminal() {
        state.task_manager().cancel(id);
    }
    Ok((task, changed))
}

#[cfg(test)]
#[path = "../tests/unit/evidence_task_jobs/mod.rs"]
mod tests;
