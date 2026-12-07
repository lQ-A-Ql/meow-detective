// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AppSettings {
    #[prost(string, tag = "1")]
    pub case_root: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "2")]
    pub image_search_paths: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(bool, tag = "3")]
    pub dev_event_trace: bool,
    #[prost(uint32, optional, tag = "4")]
    pub max_import_workers: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    pub max_analysis_workers: ::core::option::Option<u32>,
    #[prost(enumeration = "ImportAnalysisMode", tag = "6")]
    pub import_analysis_mode: i32,
    #[prost(uint32, tag = "7")]
    pub hex_chunk_bytes: u32,
    #[prost(uint32, tag = "8")]
    pub max_viewer_range_length: u32,
    #[prost(uint64, tag = "9")]
    pub max_inline_image_preview_bytes: u64,
    #[prost(uint64, tag = "10")]
    pub max_inline_media_preview_bytes: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetSettingsRequest {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetSettingsResponse {
    #[prost(oneof = "get_settings_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_settings_response::Result>,
}
/// Nested message and enum types in `GetSettingsResponse`.
pub mod get_settings_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::AppSettings),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SaveSettingsRequest {
    #[prost(message, optional, tag = "1")]
    pub settings: ::core::option::Option<AppSettings>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SaveSettingsResponse {
    #[prost(oneof = "save_settings_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<save_settings_response::Result>,
}
/// Nested message and enum types in `SaveSettingsResponse`.
pub mod save_settings_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::AppSettings),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ImportAnalysisMode {
    Unspecified = 0,
    MetadataOnly = 1,
    BudgetedContent = 2,
    FullContent = 3,
}
impl ImportAnalysisMode {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ImportAnalysisMode::Unspecified => "IMPORT_ANALYSIS_MODE_UNSPECIFIED",
            ImportAnalysisMode::MetadataOnly => "IMPORT_ANALYSIS_MODE_METADATA_ONLY",
            ImportAnalysisMode::BudgetedContent => "IMPORT_ANALYSIS_MODE_BUDGETED_CONTENT",
            ImportAnalysisMode::FullContent => "IMPORT_ANALYSIS_MODE_FULL_CONTENT",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "IMPORT_ANALYSIS_MODE_UNSPECIFIED" => Some(Self::Unspecified),
            "IMPORT_ANALYSIS_MODE_METADATA_ONLY" => Some(Self::MetadataOnly),
            "IMPORT_ANALYSIS_MODE_BUDGETED_CONTENT" => Some(Self::BudgetedContent),
            "IMPORT_ANALYSIS_MODE_FULL_CONTENT" => Some(Self::FullContent),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
