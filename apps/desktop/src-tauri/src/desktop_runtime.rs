use crate::{events::streams::EventStreams, media_protocol, state::AppState};
use std::time::Duration;
use tauri::Manager;

pub(crate) fn run_app(app: tauri::App, logs: infrastructure::logging::LogRuntime) {
    app.run(move |app, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            app.state::<EventStreams>().close();
            let state = app.state::<AppState>();
            let active = state.active_case.lock().ok().and_then(|guard| {
                guard.as_ref().map(|active| {
                    (
                        active.meta.id.0.clone(),
                        active.db_path(),
                        active.case_root.clone(),
                    )
                })
            });
            if let Some((case_id, db_path, case_root)) = active {
                state
                    .task_manager
                    .retire_case_and_drain(&case_id, Duration::from_secs(10));
                if let Ok(connection) = source_kernel::connection::open_existing_case_db(&db_path) {
                    if let Err(error) =
                        structure_runtime::structure_run_control_service::recover_case_runs(
                            &connection,
                            &case_root,
                            &case_id,
                        )
                    {
                        tracing::warn!(%error, %case_id, "Exit run recovery failed");
                    }
                }
                if let Err(error) = state.cleanup_mounts_for_case(&case_id) {
                    tracing::warn!(%error, %case_id, "Exit mount cleanup failed");
                }
            } else {
                state.task_manager.cancel_all();
            }
            state.mcp_host.shutdown();
            if let Err(error) = logs.shutdown() {
                crate::application_logging::show_failure(&error.to_string());
            }
        }
    });
}

pub(crate) fn builder() -> tauri::Builder<tauri::Wry> {
    media_protocol::register(tauri::Builder::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_updater::Builder::new()
                .pubkey(portable_updater::PUBLIC_KEY)
                .build(),
        )
        .setup(|app| {
            if let Err(error) = crate::embedded_maintenance::initialize() {
                tracing::warn!(%error, "Embedded maintenance tool unavailable");
            }
            crate::app_update::startup::acknowledge_boot();
            let state = app.state::<AppState>().inner().clone();
            state
                .set_app_handle(app.handle().clone())
                .map_err(std::io::Error::other)?;
            tauri::async_runtime::spawn(async move {
                state.mcp_host.clone().initialize(state).await;
            });
            Ok(())
        })
        .manage(AppState::default())
        .manage(EventStreams::default())
}
