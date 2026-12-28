//! MCP protocol adapter layer translating tool schemas, JSON/Protobuf
//! arguments, and application-service use cases for the embedded MCP host.
//!
//! This crate consumes `case-operations` and `transport`, keeping
//! `app-services` independent of wire DTOs and MCP tool framing.

mod admission;
mod analysis;
mod arguments;
mod catalog;
mod content_index;
mod current_case;
mod data_sources;
mod dispatch;
mod error;
mod file_read_types;
mod files;
pub mod files_codec;
mod host_settings;
mod list_files;
mod plugin_modules;
pub mod protocol;
mod queries;
mod read_file;
mod report_codec;
mod result;
mod sanitization;
mod search;
pub mod task_submission;
mod timeline;

pub use admission::McpAdmission;
pub use analysis::{execute_analysis_tool, read_analysis_report, McpHostAnalysisQueryContext};
pub use case_operations::{FileOperations, FileRuntime, FileWriteCase};
pub use catalog::{is_known_tool, tool_catalog, validate_settings};
pub use dispatch::{
    execute_query, host_operation, is_background_task, request_timeout, HostOperation,
};
pub use error::McpHostServiceError;
pub use file_read_types::{
    McpFileChunk, McpFileContent, McpFileExtractionRequest, McpFileReadEncoding,
    McpFileReadRequest, McpFileReadTarget, MCP_FILE_READ_MAX_BYTES,
};
pub use files::{analyze_image_steg, execute_file_tool, extract_file, McpHostFileQueryContext};
pub use host_settings::{load_host_settings, persist_host_settings, HostSettingsError};
pub use list_files::{file_metadata, list_files};
pub use queries::{execute_tool, McpHostQueryContext};
pub use read_file::{close_file, read_file};
pub use result::{coded, tool_response};
