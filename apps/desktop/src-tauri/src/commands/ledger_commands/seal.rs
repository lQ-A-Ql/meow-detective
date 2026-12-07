use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::ledger::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn seal_ledger_batch(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::SealRequest>(&request).and_then(|input| {
            crate::commands::command_support::require_case(state.inner(), &input.case_id)
        });
    async move {
        let result = tauri::async_runtime::spawn_blocking(move || {
            let expected = decoded?;
            let database = expected.db_path();
            let _access = expected._access;
            let connection = persistence_sqlite::open_existing(&database)
                .map_err(source_kernel::connection::command_error_from_db)?;
            app_services::ledger_service::seal_next_batch(&connection, &expected.case_id)
                .map_err(CommandError::from_typed_service_error)
        })
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|result| result);
        Response::new(super::codec::seal_response(result))
    }
}
