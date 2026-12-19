use app_services::cases::CaseReadAccess;
use app_services::evidence::{tree, EvidenceContext};
use domain::file_catalog::FileTreeRequest;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::evidence::v1 as wire, CommandError};

use super::super::support::run_optional_read_case_command;
use crate::{commands::protobuf, state::AppState};

#[tauri::command(async)]
pub fn get_file_tree_request(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = protobuf::decode::<wire::GetFileTreeRequest>(&request);
    let app_state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(request) => {
                run_optional_read_case_command(app_state, Vec::new(), move |connection, active| {
                    tree(
                        &EvidenceContext {
                            connection: connection.read(),
                            case_root: &active.case_root,
                            case_id: &active.meta.id,
                        },
                        &FileTreeRequest {
                            show_hidden: request.show_hidden,
                        },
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
