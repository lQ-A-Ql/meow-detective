//! MCP protocol adapter layer translating tool schemas, JSON/Protobuf
//! arguments, and application-service use cases for the embedded MCP host.
//!
//! This crate consumes `case-operations` and `transport`, keeping
//! `app-services` independent of wire DTOs and MCP tool framing.

mod analysis;
mod arguments;
mod catalog;
mod content_index;
mod current_case;
mod data_sources;
mod error;
mod export_destination;
mod file_read_types;
mod files;
mod list_files;
mod plugin_modules;
mod queries;
mod read_file;
mod sanitization;
mod search;
pub mod task_submission;
mod timeline;

pub use analysis::{execute_analysis_tool, read_analysis_report, McpHostAnalysisQueryContext};
pub use catalog::{is_known_tool, tool_catalog, validate_settings};
pub use error::McpHostServiceError;
pub use export_destination::resolve_export_destination;
pub use file_read_types::{
    McpFileChunk, McpFileContent, McpFileExtractionRequest, McpFileReadEncoding,
    McpFileReadRequest, McpFileReadTarget, MCP_FILE_READ_MAX_BYTES,
};
pub use files::{analyze_image_steg, execute_file_tool, extract_file, McpHostFileQueryContext};
pub use list_files::{file_metadata, list_files};
pub use queries::{execute_tool, McpHostQueryContext};
pub use read_file::{close_file, read_file};
