use app_services::evidence::{metadata, EvidenceContext};
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::evidence::v1 as wire, CommandError};

use super::super::support::run_read_case_command;
use crate::{commands::protobuf, state::AppState};

#[tauri::command(async)]
pub fn get_file_metadata(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = protobuf::decode::<wire::GetFileMetadataRequest>(&request).and_then(|request| {
        if request.file_id.is_empty() {
            Err(CommandError::invalid_input("fileId is required"))
        } else {
            Ok(request.file_id)
        }
    });
    let app_state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(file_id) => {
                run_read_case_command(app_state, move |connection, active| {
                    metadata(
                        &EvidenceContext {
                            connection,
                            case_root: &active.case_root,
                            case_id: &active.meta.id,
                        },
                        &file_id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::catalog::metadata_response(result))
    }
}
