use prost::Message;
use tauri::ipc::InvokeBody;
use transport::CommandError;

pub(super) fn decode<T: Message + Default>(body: &InvokeBody) -> Result<T, CommandError> {
    crate::commands::protobuf::decode_body(body)
        .map_err(|error| transport::viewer::invalid_request(error.message))
}

#[cfg(test)]
#[path = "../../../../tests/unit/commands/file_commands/viewer_proto.rs"]
mod tests;
