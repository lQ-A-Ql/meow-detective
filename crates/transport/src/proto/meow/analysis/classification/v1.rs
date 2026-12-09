// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ClassifiedFile {
    #[prost(string, tag = "1")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub evidence_ref: ::core::option::Option<super::super::super::evidence::v1::EvidenceRef>,
    #[prost(string, tag = "3")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub path: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub size: u64,
    #[prost(string, optional, tag = "6")]
    pub magic_type: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "7")]
    pub classification_source: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ClassificationSubcategory {
    #[prost(string, tag = "1")]
    pub name: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub file_count: u64,
    #[prost(uint64, tag = "3")]
    pub total_size: u64,
    #[prost(message, repeated, tag = "4")]
    pub files: ::prost::alloc::vec::Vec<ClassifiedFile>,
    #[prost(bool, tag = "5")]
    pub truncated: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ClassificationGroup {
    #[prost(string, tag = "1")]
    pub category: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub display_name: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub file_count: u64,
    #[prost(uint64, tag = "4")]
    pub total_size: u64,
    #[prost(message, repeated, tag = "5")]
    pub subcategories: ::prost::alloc::vec::Vec<ClassificationSubcategory>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileClassificationBoard {
    #[prost(string, tag = "1")]
    pub status: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub generated_at: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub total_files: u64,
    #[prost(uint64, tag = "4")]
    pub total_size: u64,
    #[prost(uint64, tag = "5")]
    pub magic_classified_count: u64,
    #[prost(uint64, tag = "6")]
    pub metadata_classified_count: u64,
    #[prost(message, repeated, tag = "7")]
    pub groups: ::prost::alloc::vec::Vec<ClassificationGroup>,
    #[prost(string, repeated, tag = "8")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileClassificationBoardRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, optional, tag = "3")]
    pub sample_size: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetFileClassificationBoardResponse {
    #[prost(
        oneof = "get_file_classification_board_response::Result",
        tags = "1, 2"
    )]
    pub result: ::core::option::Option<get_file_classification_board_response::Result>,
}
/// Nested message and enum types in `GetFileClassificationBoardResponse`.
pub mod get_file_classification_board_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::FileClassificationBoard),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
