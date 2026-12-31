//! Process admission, pressure monitoring and reader allocation ownership.

pub mod reader;
pub mod resource_budget;
pub mod runtime_resources;

#[derive(Debug, thiserror::Error)]
#[error("Evidence source scope changed or is no longer available")]
pub struct SourceInvalidated;
