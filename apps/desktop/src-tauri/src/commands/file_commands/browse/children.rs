use app_services::cases::CaseReadAccess;
use app_services::evidence::{children, EvidenceContext};
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::evidence::v1 as wire, CommandError};

use crate::commands::command_support::run_case_read_command;
use crate::{commands::protobuf, state::AppState};

#[tauri::command(async)]
pub fn get_file_children_request(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = protobuf::decode::<wire::GetFileChildrenRequest>(&request)
        .and_then(transport::catalog::children_request);
    let app_state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(request) => {
                run_case_read_command(app_state, move |connection, active| {
                    children(
                        &EvidenceContext {
                            connection: connection.read(),
                            case_root: &active.case_root,
                            case_id: &active.meta.id,
                        },
                        &request,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::catalog::children_response(result))
    }
}
