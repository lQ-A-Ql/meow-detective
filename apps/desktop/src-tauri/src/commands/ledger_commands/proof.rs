use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::ledger::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn get_ledger_proof(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::ProofRequest>(&request).and_then(|input| {
            let expected =
                crate::commands::command_support::require_case(state.inner(), &input.case_id)?;
            Ok((input, expected))
        });
    async move {
        let result = match decoded {
            Ok((request, expected)) => tauri::async_runtime::spawn_blocking(move || {
                let database = expected.db_path();
                let _access = expected._access;
                let connection = persistence_sqlite::open_existing_case_read_only(&database)
                    .map_err(source_kernel::connection::command_error_from_db)?;
                app_services::ledger_service::get_proof(
                    &connection,
                    &expected.case_id,
                    &request.batch_id,
                    request.sequence,
                )
                .map_err(CommandError::from_typed_service_error)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|result| result),
            Err(error) => Err(error),
        };
        Response::new(super::codec::proof_response(result))
    }
}
