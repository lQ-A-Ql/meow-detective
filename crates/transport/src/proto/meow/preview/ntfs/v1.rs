// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DataRun {
    #[prost(uint32, tag = "1")]
    pub header: u32,
    #[prost(uint32, tag = "2")]
    pub length_field_size: u32,
    #[prost(uint32, tag = "3")]
    pub offset_field_size: u32,
    #[prost(uint64, tag = "4")]
    pub cluster_count: u64,
    #[prost(sint64, optional, tag = "5")]
    pub relative_lcn: ::core::option::Option<i64>,
    #[prost(sint64, optional, tag = "6")]
    pub absolute_lcn: ::core::option::Option<i64>,
    #[prost(uint64, tag = "7")]
    pub logical_offset: u64,
    #[prost(bytes = "vec", tag = "8")]
    pub raw: ::prost::alloc::vec::Vec<u8>,
    #[prost(uint64, optional, tag = "9")]
    pub physical_offset: ::core::option::Option<u64>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Attribute {
    #[prost(uint32, tag = "1")]
    pub record_offset: u32,
    #[prost(uint32, tag = "2")]
    pub attribute_type: u32,
    #[prost(string, optional, tag = "3")]
    pub name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, tag = "4")]
    pub instance: u32,
    #[prost(bool, tag = "5")]
    pub non_resident: bool,
    #[prost(uint64, optional, tag = "6")]
    pub allocated_size: ::core::option::Option<u64>,
    #[prost(uint64, optional, tag = "7")]
    pub real_size: ::core::option::Option<u64>,
    #[prost(uint64, optional, tag = "8")]
    pub initialized_size: ::core::option::Option<u64>,
    #[prost(bytes = "vec", tag = "9")]
    pub raw: ::prost::alloc::vec::Vec<u8>,
    #[prost(message, repeated, tag = "10")]
    pub data_runs: ::prost::alloc::vec::Vec<DataRun>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceRange {
    #[prost(uint32, tag = "1")]
    pub record_offset: u32,
    #[prost(uint64, tag = "2")]
    pub source_offset: u64,
    #[prost(uint32, tag = "3")]
    pub length: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TechnicalFile {
    #[prost(uint64, tag = "1")]
    pub inode: u64,
    #[prost(uint32, tag = "2")]
    pub sequence_number: u32,
    #[prost(uint32, tag = "3")]
    pub flags: u32,
    #[prost(uint64, optional, tag = "4")]
    pub parent_reference: ::core::option::Option<u64>,
    #[prost(uint64, tag = "5")]
    pub record_offset: u64,
    #[prost(uint32, tag = "6")]
    pub record_size: u32,
    #[prost(bytes = "vec", tag = "7")]
    pub record_raw: ::prost::alloc::vec::Vec<u8>,
    #[prost(bytes = "vec", tag = "8")]
    pub record_decoded: ::prost::alloc::vec::Vec<u8>,
    #[prost(message, repeated, tag = "9")]
    pub source_ranges: ::prost::alloc::vec::Vec<SourceRange>,
    #[prost(message, repeated, tag = "10")]
    pub attributes: ::prost::alloc::vec::Vec<Attribute>,
    #[prost(message, optional, tag = "11")]
    pub binding: ::core::option::Option<super::super::super::evidence::v1::EvidenceBinding>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct TechnicalFileResponse {
    #[prost(oneof = "technical_file_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<technical_file_response::Result>,
}
/// Nested message and enum types in `TechnicalFileResponse`.
pub mod technical_file_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::TechnicalFile),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
