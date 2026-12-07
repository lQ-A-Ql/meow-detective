// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunReference {
    #[prost(string, tag = "1")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub state: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DataSourceSummary {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub imported_at: ::prost::alloc::string::String,
    #[prost(uint64, optional, tag = "6")]
    pub file_count: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "7")]
    pub storage_model: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub source_db_rel_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub index_rel_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub staging_rel_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "11")]
    pub platform: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "12")]
    pub profile: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "13")]
    pub import_state: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "14")]
    pub schema_version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "15")]
    pub last_error: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "16")]
    pub structure_run: ::core::option::Option<RunReference>,
    #[prost(string, optional, tag = "17")]
    pub catalog_version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "18")]
    pub source_hash: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "19")]
    pub hash_status: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "20")]
    pub original_disk_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "21")]
    pub original_disk_hash_status: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "22")]
    pub canonical_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "23")]
    pub evidence_size: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "24")]
    pub reader_kind: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "25")]
    pub provenance_status: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "26")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "27")]
    pub partitions: ::prost::alloc::vec::Vec<DataSourcePartition>,
    #[prost(string, optional, tag = "28")]
    pub gpt_disk_guid: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "29")]
    pub linux_root_mounts: ::prost::alloc::vec::Vec<LinuxRootMount>,
    #[prost(message, optional, tag = "30")]
    pub derivation: ::core::option::Option<DataSourceDerivation>,
    #[prost(message, optional, tag = "31")]
    pub capture: ::core::option::Option<super::super::common::v1::SourceCaptureRef>,
    #[prost(string, optional, tag = "32")]
    pub catalog_generation: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DataSourcePartition {
    #[prost(uint32, tag = "1")]
    pub index: u32,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub kind_label: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub status: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub offset: u64,
    #[prost(uint64, tag = "6")]
    pub length: u64,
    #[prost(string, optional, tag = "7")]
    pub type_guid: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub gpt_partition_uuid: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub filesystem_uuid: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub filesystem: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "11")]
    pub unlock_hint: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxRootMount {
    #[prost(uint32, tag = "1")]
    pub fstab_partition_index: u32,
    #[prost(string, tag = "2")]
    pub source_spec: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub evidence_path: ::prost::alloc::string::String,
    #[prost(uint32, tag = "4")]
    pub evidence_line: u32,
    #[prost(string, tag = "5")]
    pub status: ::prost::alloc::string::String,
    #[prost(uint32, optional, tag = "6")]
    pub resolved_partition_index: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "7")]
    pub filesystem_uuid: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub gpt_partition_uuid: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DataSourceDerivationParent {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub kind: ::prost::alloc::string::String,
    #[prost(uint64, tag = "4")]
    pub revision: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DataSourceDerivationLocator {
    #[prost(string, tag = "1")]
    pub parent_data_source_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub parent_file_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "3")]
    pub nested_file_path: ::prost::alloc::string::String,
    #[prost(uint64, tag = "4")]
    pub offset: u64,
    #[prost(uint64, tag = "5")]
    pub length: u64,
    #[prost(string, tag = "6")]
    pub probe_kind: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DataSourceDerivation {
    #[prost(string, tag = "1")]
    pub relation_kind: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "2")]
    pub parents: ::prost::alloc::vec::Vec<DataSourceDerivationParent>,
    #[prost(message, optional, tag = "3")]
    pub locator: ::core::option::Option<DataSourceDerivationLocator>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CaseMetrics {
    #[prost(uint64, tag = "1")]
    pub data_source_count: u64,
    #[prost(uint64, tag = "2")]
    pub indexed_file_count: u64,
    #[prost(uint64, tag = "3")]
    pub timeline_event_count: u64,
    #[prost(uint64, tag = "4")]
    pub artifact_count: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RecentObject {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub title: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub detail: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub time: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub kind: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "6")]
    pub file_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetDataSourcesRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DataSources {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<DataSourceSummary>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetDataSourcesResponse {
    #[prost(oneof = "get_data_sources_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_data_sources_response::Result>,
}
/// Nested message and enum types in `GetDataSourcesResponse`.
pub mod get_data_sources_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::DataSources),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetCaseMetricsRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetCaseMetricsResponse {
    #[prost(oneof = "get_case_metrics_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_case_metrics_response::Result>,
}
/// Nested message and enum types in `GetCaseMetricsResponse`.
pub mod get_case_metrics_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::CaseMetrics),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetRecentObjectsRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RecentObjects {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<RecentObject>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetRecentObjectsResponse {
    #[prost(oneof = "get_recent_objects_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_recent_objects_response::Result>,
}
/// Nested message and enum types in `GetRecentObjectsResponse`.
pub mod get_recent_objects_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::RecentObjects),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RenameDataSourceRequest {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RenameDataSourceResult {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RenameDataSourceResponse {
    #[prost(oneof = "rename_data_source_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<rename_data_source_response::Result>,
}
/// Nested message and enum types in `RenameDataSourceResponse`.
pub mod rename_data_source_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::RenameDataSourceResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
