use app_services::evidence::{children, EvidenceContext};
use domain::file_catalog::FileChildrenPage;
use persistence_sqlite::CaseReadAccess;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::evidence::v1 as wire, CommandError};

use super::super::support::run_optional_read_case_command;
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
                let empty = FileChildrenPage {
                    children: Vec::new(),
                    total_count: 0,
                    offset: request.offset,
                    limit: request.limit,
                    truncated: false,
                };
                run_optional_read_case_command(app_state, empty, move |connection, active| {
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
