use crate::{commands::command_support::ActiveCaseSnapshot, state::AppState};
use persistence_sqlite::repositories::mcp_task_binding_repo::McpTaskBindingRepo;
use transport::CommandError;

pub(crate) fn recover_pending(
    state: &AppState,
    active: &ActiveCaseSnapshot,
) -> Result<(), CommandError> {
    let connection = source_kernel::connection::open_existing_case_db(&active.db_path())
        .map_err(source_kernel::connection::command_error_from_db)?;
    let pending = McpTaskBindingRepo::new(&connection)
        .pending_dispatches(&active.case_id)
        .map_err(CommandError::from_service_error)?;
    for (id, kind, payload) in pending {
        if state.task_manager.is_running(&id) {
            continue;
        }
        match kind.as_str() {
            "contentIndex" => {
                let plan = app_services::evidence_tasks::plan_relaunch(
                    &connection,
                    &active.case_root,
                    &active.meta.id,
                    &id,
                )?;
                let app = state
                    .app_handle()
                    .ok_or_else(|| CommandError::internal("桌面应用句柄尚未初始化"))?;
                crate::evidence_task_jobs::launch(state.clone(), app, active.clone(), plan)?;
            }
            "Report export" => {
                let request =
                    serde_json::from_str(&payload).map_err(CommandError::from_service_error)?;
                crate::mcp_report_task::start_existing(
                    state,
                    &active.meta,
                    &active.case_root,
                    request,
                    id,
                )?;
            }
            _ => {
                return Err(CommandError::internal(
                    "MCP task dispatch has an unknown kind",
                ))
            }
        }
    }
    Ok(())
}
