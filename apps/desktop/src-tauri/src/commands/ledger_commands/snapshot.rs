use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::ledger::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn get_ledger_snapshot(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::SnapshotRequest>(&request).and_then(|input| {
            let expected =
                crate::commands::command_support::require_case(state.inner(), &input.case_id)?;
            Ok((input, expected))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((request, expected)) => tauri::async_runtime::spawn_blocking(move || {
                let database = expected.db_path();
                let _access = expected._access;
                app_services::ledger_service::LedgerService::snapshot(
                    &state.ledger,
                    &database,
                    &expected.case_id,
                    &expected.session_id,
                    app_services::ledger_service::LedgerPageRequest {
                        limit: request.limit,
                        cursor: request.cursor,
                    },
                )
                .map_err(CommandError::from_typed_service_error)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|result| result),
            Err(error) => Err(error),
        };
        Response::new(super::codec::snapshot_response(result))
    }
}
