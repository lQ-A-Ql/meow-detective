use crate::state::ActiveCaseSnapshot;
use crate::state::AppState;
use transport::CommandError;

pub(crate) fn recover_pending(
    state: &AppState,
    active: &ActiveCaseSnapshot,
) -> Result<(), CommandError> {
    let mut connection = app_services::cases::open_existing_case_db(&active.db_path())
        .map_err(CommandError::from_typed_service_error)?;
    let pending = app_services::tasks::pending_dispatches(&connection, &active.case_id)
        .map_err(CommandError::from_typed_service_error)?;
    for (id, kind, payload) in pending {
        if state.task_manager().is_running(&id) {
            continue;
        }
        let result = recover_one(state, active, &mut connection, &id, &kind, &payload);
        if let Err(error) = result {
            tracing::warn!(task_id=%id, %error, "MCP dispatch recovery failed");
            if let Err(db_error) = app_services::tasks::fail_pending_dispatch(
                &mut connection,
                &active.meta.id,
                &domain::JobId(id),
                &error.code,
            ) {
                tracing::error!(%db_error, "Failed to persist MCP dispatch failure");
            }
        }
    }
    Ok(())
}

fn recover_one(
    state: &AppState,
    active: &ActiveCaseSnapshot,
    connection: &mut app_services::cases::CaseWriteSession,
    id: &str,
    kind: &str,
    payload: &str,
) -> Result<(), CommandError> {
    match kind {
        "contentIndex" => {
            let plan = app_services::tasks::plan_relaunch(
                &*connection,
                &active.case_root,
                &active.meta.id,
                id,
            )
            .map_err(CommandError::from_typed_service_error)?;
            let app = state
                .app_handle()
                .ok_or_else(|| CommandError::internal("桌面应用句柄尚未初始化"))?;
            let session = app_services::cases::open_existing_case_db(&active.db_path())
                .map_err(CommandError::from_typed_service_error)?;
            crate::evidence_task_jobs::launch(state.clone(), app, active.clone(), plan, session)?;
        }
        "Report export" => {
            let request = serde_json::from_str(payload).map_err(|error| {
                CommandError::internal(format!("Persisted report request is invalid: {error}"))
            })?;
            crate::mcp_report_task::start_existing(
                state,
                &active.meta,
                &active.case_root,
                request,
                id.to_owned(),
                connection,
            )?;
        }
        _ => {
            return Err(CommandError::internal(
                "MCP task dispatch has an unknown kind",
            ))
        }
    }
    Ok(())
}
