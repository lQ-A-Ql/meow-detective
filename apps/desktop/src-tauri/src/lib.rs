mod analysis_task_jobs;
mod app_update;
mod application_logging;
mod bitlocker_key_store;
mod cache_invalidation;
mod case_projection_jobs;
mod command_registry;
mod commands;
#[cfg(feature = "emulation")]
mod emulation_registry;
pub mod events;
mod evidence_task_jobs;
mod job_admission;
#[cfg(feature = "mcp")]
mod mcp_host;
#[cfg(feature = "mcp")]
mod mcp_report_task;
mod media_protocol;
#[cfg(feature = "mount")]
mod mount_backend;
#[cfg(feature = "mount")]
mod mount_registry;
#[cfg(feature = "mount")]
mod physical_mount_registry;
mod platform_security;
mod post_import_scheduler;
pub mod state;

use command_registry::*;

#[macro_use]
mod command_handler;

mod desktop_runtime;
#[cfg(feature = "emulation")]
mod embedded_maintenance;
pub fn run() {
    let (logs, _log_guard) = application_logging::initialize();
    tracing::info!("Meow~Detective starting");
    if app_update::startup::recover_if_needed() {
        return;
    }
    let settings_path = state::AppState::config_dir().join("app-settings.json");
    let _resources =
        app_services::AppResourceRuntime::start(&settings_path).unwrap_or_else(|error| {
            tracing::error!(%error, "Resource profile activation failed");
            let _ = logs.shutdown();
            application_logging::show_failure(&format!(
                "Requested resource profile could not be activated: {error}"
            ));
            std::process::exit(1);
        });
    let app = desktop_runtime::builder()
        .manage(app_services::ApplicationLogService::new(logs.clone()))
        .invoke_handler(desktop_command_handler!())
        .build(tauri::generate_context!())
        .unwrap_or_else(|error| {
            tracing::error!("Failed to run Tauri application: {error}");
            let _ = logs.shutdown();
            application_logging::show_failure(
                "Meow~Detective could not initialize its desktop window.",
            );
            std::process::exit(1);
        });
    desktop_runtime::run_app(app, logs);
}

#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
