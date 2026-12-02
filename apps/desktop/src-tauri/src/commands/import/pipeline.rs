//! Commands for unified import submission and cancellation.

use tauri::{AppHandle, State};
use transport::{
    commands::ImportDataSourceRequest, dto::StructureRunSubmissionResultDto, CommandError,
};

use crate::state::AppState;

/// Tauri command: Import a data source into the current case.
#[tauri::command]
pub async fn import_data_source(
    state: State<'_, AppState>,
    app: AppHandle,
    request: ImportDataSourceRequest,
) -> Result<StructureRunSubmissionResultDto, CommandError> {
    super::schedule::import_data_source(state, app, request).await
}

/// Tauri command: Cancel an in-progress import job.
#[tauri::command]
pub async fn cancel_import(
    state: State<'_, AppState>,
    app: AppHandle,
    job_id: String,
) -> Result<String, CommandError> {
    super::cancellation::cancel_import(state, app, job_id).await
}

#[cfg(test)]
#[path = "../../../tests/unit/commands/import/pipeline.rs"]
mod tests;
