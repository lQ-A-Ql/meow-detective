use std::sync::{atomic::AtomicBool, Arc};

use domain::structure::RunState;
use tauri::AppHandle;
use transport::CommandError;

use crate::events::event_bridge;

pub(super) use app_services::structure_import_execution::StructureImportJob;

pub(super) fn execute(
    job: StructureImportJob,
    cancel: Arc<AtomicBool>,
    app: Option<AppHandle>,
) -> Result<(), CommandError> {
    let outcome = app_services::structure_import_execution::execute(&job, cancel, || {
        if let Some(app) = &app {
            event_bridge::emit_job_started(app, &job.case_id.0, &job.job_id.0, "Import started");
        }
    });
    if let Some(app) = &app {
        match &outcome {
            Ok(RunState::Succeeded | RunState::Partial) => {
                event_bridge::emit_job_completed(
                    app,
                    &job.case_id.0,
                    &job.job_id.0,
                    "Import completed",
                );
            }
            Ok(RunState::Cancelled) => {
                event_bridge::emit_job_cancelled(
                    app,
                    &job.case_id.0,
                    &job.job_id.0,
                    "Import cancelled",
                );
            }
            _ => event_bridge::emit_job_failed(app, &job.case_id.0, &job.job_id.0, "Import failed"),
        }
    }
    outcome.map(|_| ())
}
