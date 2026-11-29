use std::sync::Arc;

use app_services::import_job_coordinator::{submit, ImportSubmission, ImportSubmissionEvents};
use app_services::{active_case, import_analysis, import_precheck};
use tauri::AppHandle;
use transport::CommandError;

use super::super::background_job::{run_background_import_job, BackgroundImportJob};
use super::super::events::TauriImportEventSink;

// Pre-existing signature, not expanded by lifecycle work; the seven-parameter
// worker/analysis group predates the capability lifecycle, and `app_state` was
// threaded through to feed `BackgroundImportJob` rather than restructured here.
#[allow(clippy::too_many_arguments)]
pub fn schedule_import_for_active_case(
    active: &active_case::ActiveCase,
    import_config: import_precheck::ImportSourceConfig,
    app: Option<&AppHandle>,
    task_manager: Arc<crate::state::TaskManager>,
    app_state: &crate::state::AppState,
    max_import_workers: Option<usize>,
    max_analysis_workers: Option<usize>,
    analysis_mode: import_analysis::ImportAnalysisMode,
) -> Result<String, CommandError> {
    let case_id = active.meta.id.clone();
    let case_root = active.case_root.clone();
    let db_path = active.db_path();
    let source_name = import_config.source_name.clone();
    let connection = app_services::connection::open_existing_case_db(&db_path)
        .map_err(app_services::connection::command_error_from_db)?;
    let events = app.map(TauriImportEventSink::new);
    let app_handle = app.cloned();
    let task_manager_for_body = Arc::clone(&task_manager);
    let state = app_state.clone();
    submit(
        ImportSubmission {
            connection: &connection,
            case_id: &active.meta.id,
            tasks: &task_manager,
            kind: "Import data source",
            detail: &format!("Queued import for {source_name}"),
            events: events
                .as_ref()
                .map(|events| events as &dyn ImportSubmissionEvents),
        },
        move |job_id, cancel| {
            let background_job = BackgroundImportJob {
                db_path,
                case_id,
                case_root,
                import_config,
                job_id,
                max_import_workers,
                max_analysis_workers,
                analysis_mode,
                app_state: state,
            };
            move || {
                run_background_import_job(
                    background_job,
                    app_handle.as_ref(),
                    cancel,
                    task_manager_for_body,
                )
                .map_err(|error| error.message)
            }
        },
    )
}
