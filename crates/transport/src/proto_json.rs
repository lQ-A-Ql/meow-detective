use std::sync::LazyLock;

use prost::Message;
use prost_reflect::{DescriptorPool, DynamicMessage, MessageDescriptor};
use serde_json::Value;

static DESCRIPTORS: LazyLock<DescriptorPool> = LazyLock::new(|| {
    DescriptorPool::decode(include_bytes!("../schema/meow-descriptor.bin").as_slice())
        .expect("generated Protobuf descriptors are valid")
});

#[derive(Debug, thiserror::Error)]
pub enum ProtoJsonError {
    #[error("unknown Protobuf message: {0}")]
    UnknownMessage(String),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Binary(#[from] prost::DecodeError),
}

impl domain::error::ServiceErrorCategory for ProtoJsonError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::UnknownMessage(_) => domain::error::ErrorCategory::Internal,
            Self::Json(_) | Self::Binary(_) => domain::error::ErrorCategory::Parser,
        }
    }
}

fn descriptor(name: &str) -> Result<MessageDescriptor, ProtoJsonError> {
    DESCRIPTORS
        .get_message_by_name(name)
        .ok_or_else(|| ProtoJsonError::UnknownMessage(name.to_owned()))
}

pub fn from_value<M: Message + Default>(name: &str, value: Value) -> Result<M, ProtoJsonError> {
    let message = DynamicMessage::deserialize(descriptor(name)?, value)?;
    message.transcode_to().map_err(Into::into)
}

pub fn to_value<M: Message>(name: &str, value: &M) -> Result<Value, ProtoJsonError> {
    let mut message = DynamicMessage::new(descriptor(name)?);
    message.transcode_from(value)?;
    serde_json::to_value(message).map_err(Into::into)
}
