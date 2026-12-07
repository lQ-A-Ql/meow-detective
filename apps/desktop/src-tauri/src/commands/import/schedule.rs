//! Import command scheduling facade.

use tauri::AppHandle;
use transport::{proto::meow::imports::v1 as wire, CommandError};

use crate::state::AppState;

mod preparation;
mod request;
mod structure_queue;

pub async fn import_data_source(
    state: AppState,
    app: AppHandle,
    request: wire::ImportDataSourceRequest,
    active: crate::commands::command_support::ActiveCaseSnapshot,
) -> Result<domain::source_query::RunReference, CommandError> {
    request::import_data_source(state, app, request, active).await
}

#[cfg(test)]
#[path = "../../../tests/unit/commands/import/schedule_test.rs"]
mod tests;
