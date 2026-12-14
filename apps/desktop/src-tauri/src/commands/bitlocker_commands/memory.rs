use crate::commands::command_support::run_active_case_command;
use crate::state::AppState;
use std::path::PathBuf;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::bitlocker::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn unlock_bitlocker_with_memory_image(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = crate::commands::protobuf::decode::<wire::MemoryUnlockRequest>(&request)
        .and_then(|input| {
            let path = PathBuf::from(&input.memory_image_path);
            let revision = transport::bitlocker::source_revision(input.source_revision)?;
            if !path.is_file() || std::fs::File::open(&path).is_err() {
                return Err(CommandError::invalid_input(
                    "The selected memory image is not a readable file",
                ));
            }
            Ok((
                domain::bitlocker::BitLockerVolumeTarget {
                    source_revision: revision,
                    partition_index: input.partition_index,
                },
                path,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((input, path)) => {
                let preview = state.preview_runtime().clone();
                let runtime = state.bitlocker_runtime().clone();
                let keys = state.bitlocker_key_store().clone();
                run_active_case_command(state, move |connection, active| {
                    let context = app_services::bitlocker_service::BitLockerRuntimeContext::new(
                        &preview,
                        &runtime,
                        keys.as_ref(),
                    );
                    let source = super::support::resolve(connection, active, &input)?;
                    app_services::bitlocker_service::unlock_bitlocker_with_memory_image(
                        connection, &source, &path, context,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::bitlocker::volume_response(result))
    }
}
