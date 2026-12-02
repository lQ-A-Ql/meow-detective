//! Import command scheduling facade.

use app_services::import_precheck;
use tauri::{AppHandle, State};
use transport::{
    commands::ImportDataSourceRequest, dto::StructureRunSubmissionResultDto, CommandError,
};

use crate::state::AppState;

mod preparation;
mod request;
mod structure_queue;

pub async fn import_data_source(
    state: State<'_, AppState>,
    app: AppHandle,
    request: ImportDataSourceRequest,
) -> Result<StructureRunSubmissionResultDto, CommandError> {
    request::import_data_source(state, app, request).await
}

pub(crate) fn import_config_error_to_command_error(
    error: import_precheck::ImportSourceConfigError,
) -> CommandError {
    preparation::map_import_config_error(error)
}

#[cfg(test)]
#[path = "../../../tests/unit/commands/import/schedule_test.rs"]
mod tests;
