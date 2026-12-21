use app_services::cases::CaseReadAccess;
use app_services::evidence::{tree, EvidenceContext};
use domain::file_catalog::FileTreeRequest;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::evidence::v1 as wire, CommandError};

use crate::{
    commands::{command_support::run_bound_case_read_command, protobuf},
    state::{require_case, AppState},
};

#[tauri::command(async)]
pub fn get_file_tree_request(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = protobuf::decode::<wire::GetFileTreeRequest>(&request).and_then(|input| {
        let active = require_case(state.inner(), &input.case_id)?;
        Ok((active, input.show_hidden))
    });
    let app_state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, show_hidden)) => {
                run_bound_case_read_command(app_state, active, move |connection, active| {
                    tree(
                        &EvidenceContext {
                            connection: connection.read(),
                            case_root: &active.case_root,
                            case_id: &active.meta.id,
                        },
                        &FileTreeRequest { show_hidden },
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::catalog::tree_response(result))
    }
}
