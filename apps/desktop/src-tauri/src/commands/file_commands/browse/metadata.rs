use app_services::cases::CaseReadAccess;
use app_services::evidence::{metadata, EvidenceContext};
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::evidence::v1 as wire, CommandError};

use crate::commands::command_support::run_case_read_command;
use crate::{commands::protobuf, state::AppState};

#[tauri::command(async)]
pub fn get_file_metadata(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = protobuf::decode::<wire::GetFileMetadataRequest>(&request).and_then(|request| {
        let file_ref = request
            .file_ref
            .ok_or_else(|| CommandError::invalid_input("fileRef is required"))?;
        transport::evidence_reference::file_from_proto(&file_ref)
            .map_err(|error| CommandError::invalid_input(error.to_string()))
    });
    let app_state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(file_ref) => {
                run_case_read_command(app_state, move |connection, active| {
                    metadata(
                        &EvidenceContext {
                            connection: connection.read(),
                            case_root: &active.case_root,
                            case_id: &active.meta.id,
                        },
                        &file_ref,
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
