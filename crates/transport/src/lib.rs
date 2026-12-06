pub mod binding;
pub mod commands;
pub mod dto;
pub mod errors;
pub mod events;
pub mod mcp_files;
pub mod paging;
pub mod proto;
pub mod proto_json;
pub mod viewer;

pub use errors::{ApiErrorDto, CommandError, ErrorCategory, ServiceErrorCategory};
