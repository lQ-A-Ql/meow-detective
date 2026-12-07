// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReportScope {
    #[prost(bool, tag = "1")]
    pub operating_system: bool,
    #[prost(bool, tag = "2")]
    pub hardware: bool,
    #[prost(bool, tag = "3")]
    pub browsers: bool,
    #[prost(bool, tag = "4")]
    pub email: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExportReportRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(enumeration = "ReportFormat", tag = "2")]
    pub format: i32,
    #[prost(message, optional, tag = "3")]
    pub scope: ::core::option::Option<ReportScope>,
    #[prost(string, optional, tag = "4")]
    pub data_source_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "5")]
    pub analysis_receipts: ::prost::alloc::vec::Vec<super::super::evidence::v1::ReceiptRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SaveReportRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub report_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub destination: ::prost::alloc::string::String,
    #[prost(bool, tag = "4")]
    pub overwrite: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetReportHistoryRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetAnalysisReportRequest {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "2")]
    pub analysis_receipts: ::prost::alloc::vec::Vec<super::super::evidence::v1::ReceiptRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReportHistoryItem {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub created_by: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub created_at: ::prost::alloc::string::String,
    #[prost(enumeration = "ReportStatus", tag = "5")]
    pub status: i32,
    #[prost(uint32, optional, tag = "6")]
    pub progress: ::core::option::Option<u32>,
    #[prost(message, optional, tag = "7")]
    pub request: ::core::option::Option<ExportReportRequest>,
    #[prost(string, optional, tag = "8")]
    pub error_code: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub error_message: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "10")]
    pub file_size: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "11")]
    pub sha256: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReportHistory {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<ReportHistoryItem>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetReportHistoryResponse {
    #[prost(oneof = "get_report_history_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_report_history_response::Result>,
}
/// Nested message and enum types in `GetReportHistoryResponse`.
pub mod get_report_history_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ReportHistory),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExportReportResponse {
    #[prost(oneof = "export_report_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<export_report_response::Result>,
}
/// Nested message and enum types in `ExportReportResponse`.
pub mod export_report_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ReportHistoryItem),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SaveReportResult {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SaveReportResponse {
    #[prost(oneof = "save_report_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<save_report_response::Result>,
}
/// Nested message and enum types in `SaveReportResponse`.
pub mod save_report_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::SaveReportResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReportEntity {
    #[prost(string, tag = "1")]
    pub identity: ::prost::alloc::string::String,
    #[prost(map = "string, string", tag = "2")]
    pub fields:
        ::std::collections::HashMap<::prost::alloc::string::String, ::prost::alloc::string::String>,
    #[prost(map = "string, uint64", tag = "3")]
    pub counts: ::std::collections::HashMap<::prost::alloc::string::String, u64>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReportSection {
    #[prost(uint64, tag = "1")]
    pub record_count: u64,
    #[prost(bool, tag = "2")]
    pub partial: bool,
    #[prost(message, repeated, tag = "3")]
    pub entities: ::prost::alloc::vec::Vec<ReportEntity>,
    #[prost(map = "string, uint64", tag = "4")]
    pub counts: ::std::collections::HashMap<::prost::alloc::string::String, u64>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReportSourceSummary {
    #[prost(message, optional, tag = "1")]
    pub operating_system: ::core::option::Option<ReportSection>,
    #[prost(message, optional, tag = "2")]
    pub hardware: ::core::option::Option<ReportSection>,
    #[prost(message, optional, tag = "3")]
    pub browsers: ::core::option::Option<ReportSection>,
    #[prost(message, optional, tag = "4")]
    pub email: ::core::option::Option<ReportSection>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReportSource {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub platform: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub generation: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "5")]
    pub analysis_receipt: ::core::option::Option<super::super::evidence::v1::ReceiptRef>,
    #[prost(string, tag = "6")]
    pub result_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub result_manifest_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub hash_status: ::prost::alloc::string::String,
    #[prost(bool, tag = "9")]
    pub summary_available: bool,
    #[prost(message, optional, tag = "10")]
    pub summary: ::core::option::Option<ReportSourceSummary>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReportDocument {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub case_name: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub case_number: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub examiner: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub generated_at: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "6")]
    pub scope: ::core::option::Option<ReportScope>,
    #[prost(message, repeated, tag = "7")]
    pub sources: ::prost::alloc::vec::Vec<ReportSource>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ReportFormat {
    Unspecified = 0,
    Html = 1,
    Csv = 2,
    Json = 3,
    Markdown = 4,
}
impl ReportFormat {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ReportFormat::Unspecified => "REPORT_FORMAT_UNSPECIFIED",
            ReportFormat::Html => "REPORT_FORMAT_HTML",
            ReportFormat::Csv => "REPORT_FORMAT_CSV",
            ReportFormat::Json => "REPORT_FORMAT_JSON",
            ReportFormat::Markdown => "REPORT_FORMAT_MARKDOWN",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "REPORT_FORMAT_UNSPECIFIED" => Some(Self::Unspecified),
            "REPORT_FORMAT_HTML" => Some(Self::Html),
            "REPORT_FORMAT_CSV" => Some(Self::Csv),
            "REPORT_FORMAT_JSON" => Some(Self::Json),
            "REPORT_FORMAT_MARKDOWN" => Some(Self::Markdown),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ReportStatus {
    Unspecified = 0,
    Running = 1,
    Completed = 2,
    Failed = 3,
    Cancelled = 4,
}
impl ReportStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ReportStatus::Unspecified => "REPORT_STATUS_UNSPECIFIED",
            ReportStatus::Running => "REPORT_STATUS_RUNNING",
            ReportStatus::Completed => "REPORT_STATUS_COMPLETED",
            ReportStatus::Failed => "REPORT_STATUS_FAILED",
            ReportStatus::Cancelled => "REPORT_STATUS_CANCELLED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "REPORT_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "REPORT_STATUS_RUNNING" => Some(Self::Running),
            "REPORT_STATUS_COMPLETED" => Some(Self::Completed),
            "REPORT_STATUS_FAILED" => Some(Self::Failed),
            "REPORT_STATUS_CANCELLED" => Some(Self::Cancelled),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
