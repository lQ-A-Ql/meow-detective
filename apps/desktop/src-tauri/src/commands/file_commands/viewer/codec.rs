use prost::Message;
use tauri::ipc::InvokeBody;
use transport::CommandError;

pub(super) fn decode<T: Message + Default>(body: &InvokeBody) -> Result<T, CommandError> {
    let InvokeBody::Raw(bytes) = body else {
        return Err(transport::viewer::invalid_request(
            "Protobuf binary request is required",
        ));
    };
    if bytes.len() > 1024 * 1024 {
        return Err(transport::viewer::invalid_request(
            "Protobuf request exceeds the size limit",
        ));
    }
    T::decode(bytes.as_slice())
        .map_err(|error| transport::viewer::invalid_request(error.to_string()))
}

#[cfg(test)]
#[path = "../../../../tests/unit/commands/file_commands/viewer_proto.rs"]
mod tests;
