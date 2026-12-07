use prost::Message;
use tauri::ipc::{InvokeBody, Request};
use transport::CommandError;

pub(super) fn decode<T: Message + Default>(request: &Request<'_>) -> Result<T, CommandError> {
    decode_body(request.body())
}

pub(super) fn decode_body<T: Message + Default>(body: &InvokeBody) -> Result<T, CommandError> {
    let InvokeBody::Raw(bytes) = body else {
        return Err(CommandError::invalid_input(
            "Protobuf binary request is required",
        ));
    };
    if bytes.len() > 1024 * 1024 {
        return Err(CommandError::invalid_input(
            "Protobuf request exceeds the size limit",
        ));
    }
    T::decode(bytes.as_slice()).map_err(|error| CommandError::invalid_input(error.to_string()))
}
