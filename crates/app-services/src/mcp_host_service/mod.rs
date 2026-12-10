//! Tool catalog and use cases shared by the desktop and embedded MCP server.
mod analysis;
mod arguments;
mod catalog;
mod content_index;
mod current_case;
mod data_sources;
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
pub use export_destination::resolve_export_destination;
pub use file_read_types::{
    McpFileChunk, McpFileContent, McpFileExtractionRequest, McpFileReadEncoding,
    McpFileReadRequest, McpFileReadTarget, MCP_FILE_READ_MAX_BYTES,
};
pub use files::{analyze_image_steg, extract_file};
pub use files::{execute_file_tool, McpHostFileQueryContext};
pub use list_files::{file_metadata, list_files};
pub use queries::{execute_tool, McpHostQueryContext};
pub use read_file::{close_file, read_file};

#[derive(Debug, thiserror::Error)]
pub enum McpHostServiceError {
    #[error("工具名称或参数无效")]
    InvalidInput,
    #[error("工具参数无效：{0}")]
    Invalid(String),
    #[error("未找到指定数据源、插件或文件")]
    NotFound,
    #[error("未找到：{0}")]
    NotFoundDetail(String),
    #[error("读取文件失败")]
    File(#[source] evidence_access::file_service::FileServiceError),
    #[error("读取文件 {file_id} 失败：{source}")]
    FileRead {
        file_id: String,
        #[source]
        source: evidence_access::file_service::FileServiceError,
    },
    #[error("文件读取不完整，请检查数据源状态")]
    IncompleteRead,
    #[error("该文件的存储格式暂不支持读取")]
    UnsupportedFile,
    #[error("该数据块不是有效的 UTF-8，请使用 auto 或 base64 编码")]
    InvalidUtf8,
    #[error("读取数据源信息失败")]
    DataSource(#[from] evidence_access::file_service::FileServiceError),
    #[error("读取分析数据失败")]
    Analysis(#[source] analysis_core::analysis_service::AnalysisServiceError),
    #[error("读取报告摘要失败")]
    Report(#[from] crate::report::ReportError),
    #[error("registry browser request failed: {0}")]
    Registry(#[from] analysis_core::registry_browser_service::RegistryBrowserError),
    #[error("读取数据源 {data_source_id} 失败：{source}")]
    SourceRead {
        data_source_id: String,
        #[source]
        source: Box<McpHostServiceError>,
    },
    #[error("当前数据源平台不支持该工具：{0}")]
    UnsupportedPlatform(String),
    #[error("读取时间线失败")]
    Timeline(#[source] crate::timeline_service::TimelineServiceError),
    #[error("读取时间线事件 {event_id} 失败：{source}")]
    TimelineRead {
        event_id: String,
        #[source]
        source: crate::timeline_service::TimelineServiceError,
    },
    #[error("读取全局索引失败")]
    Search(#[source] crate::search_service::SearchError),
    #[error("读取内容索引状态失败")]
    ContentIndex(#[source] crate::content_index_service::ContentIndexError),
    #[error("读取证据任务失败")]
    EvidenceTask(#[source] Box<crate::evidence_tasks::EvidenceTaskError>),
    #[error("读取案件概览失败")]
    Overview,
    #[error("读取关联分析失败")]
    Correlation,
    #[error("无法生成工具结果")]
    Json(#[from] serde_json::Error),
    #[error("无法编码 MCP 文件响应：{0}")]
    ProtoJson(#[from] transport::proto_json::ProtoJsonError),
    #[error("工具结果超过 1 MiB，请使用分页参数缩小结果")]
    ResultTooLarge,
    #[error("文件提取失败：{0}")]
    Extraction(String),
}

impl domain::error::ServiceErrorCategory for McpHostServiceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::InvalidInput
            | Self::Invalid(_)
            | Self::NotFound
            | Self::NotFoundDetail(_)
            | Self::InvalidUtf8
            | Self::ResultTooLarge => domain::error::ErrorCategory::Validation,
            Self::Extraction(_) => domain::error::ErrorCategory::Io,
            Self::File(error) => error.category(),
            Self::FileRead { source, .. } => source.category(),
            Self::Analysis(error) => error.category(),
            Self::Report(error) => error.category(),
            Self::Registry(error) => error.category(),
            Self::SourceRead { source, .. } => source.category(),
            Self::UnsupportedPlatform(_) => domain::error::ErrorCategory::Unsupported,
            Self::Timeline(error) => error.category(),
            Self::TimelineRead { source, .. } => source.category(),
            Self::Search(error) => error.category(),
            Self::ContentIndex(error) => error.category(),
            Self::EvidenceTask(error) => error.category(),
            Self::IncompleteRead => domain::error::ErrorCategory::Parser,
            Self::UnsupportedFile => domain::error::ErrorCategory::Unsupported,
            _ => domain::error::ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::File(error) | Self::DataSource(error) => error.code(),
            Self::FileRead { source, .. } => source.code(),
            Self::SourceRead { source, .. } => source.code(),
            Self::Registry(error) => error.code(),
            Self::ContentIndex(error) => error.code(),
            Self::EvidenceTask(error) => error.code(),
            _ => None,
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        match self {
            Self::Registry(error) => error.user_message(),
            _ => None,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        match self {
            Self::File(error) | Self::DataSource(error) => error.recoverable(),
            Self::FileRead { source, .. } => source.recoverable(),
            Self::SourceRead { source, .. } => source.recoverable(),
            Self::Registry(error) => error.recoverable(),
            _ => None,
        }
    }

    fn safe_details(&self) -> Option<serde_json::Value> {
        match self {
            Self::Registry(error) => error.safe_details(),
            _ => None,
        }
    }
}
