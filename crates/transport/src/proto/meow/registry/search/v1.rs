// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistrySearchRequest {
    #[prost(message, optional, tag = "1")]
    pub file_ref: ::core::option::Option<super::super::super::evidence::v1::EvidenceRef>,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub query: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistrySearchHit {
    #[prost(string, tag = "1")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub path: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub name: ::prost::alloc::string::String,
    #[prost(uint32, tag = "4")]
    pub cell_offset: u32,
    #[prost(string, tag = "5")]
    pub matched_field: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub preview: ::prost::alloc::string::String,
    #[prost(uint32, tag = "7")]
    pub key_cell_offset: u32,
    #[prost(uint32, optional, tag = "8")]
    pub value_index: ::core::option::Option<u32>,
    #[prost(uint64, optional, tag = "9")]
    pub data_offset: ::core::option::Option<u64>,
    #[prost(enumeration = "RegistryOverlaySource", tag = "10")]
    pub overlay_source: i32,
    #[prost(enumeration = "RegistryOverlaySource", tag = "11")]
    pub data_overlay_source: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistrySearchPage {
    #[prost(message, repeated, tag = "1")]
    pub hits: ::prost::alloc::vec::Vec<RegistrySearchHit>,
    #[prost(uint32, tag = "2")]
    pub scanned_keys: u32,
    #[prost(uint32, tag = "3")]
    pub scanned_values: u32,
    #[prost(uint32, tag = "4")]
    pub skipped_count: u32,
    #[prost(bool, tag = "5")]
    pub truncated: bool,
    #[prost(uint64, tag = "6")]
    pub total_matches: u64,
    #[prost(bool, tag = "7")]
    pub complete: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum RegistryOverlaySource {
    Unspecified = 0,
    Base = 1,
    Recovered = 2,
    Merged = 3,
}
impl RegistryOverlaySource {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            RegistryOverlaySource::Unspecified => "REGISTRY_OVERLAY_SOURCE_UNSPECIFIED",
            RegistryOverlaySource::Base => "REGISTRY_OVERLAY_SOURCE_BASE",
            RegistryOverlaySource::Recovered => "REGISTRY_OVERLAY_SOURCE_RECOVERED",
            RegistryOverlaySource::Merged => "REGISTRY_OVERLAY_SOURCE_MERGED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "REGISTRY_OVERLAY_SOURCE_UNSPECIFIED" => Some(Self::Unspecified),
            "REGISTRY_OVERLAY_SOURCE_BASE" => Some(Self::Base),
            "REGISTRY_OVERLAY_SOURCE_RECOVERED" => Some(Self::Recovered),
            "REGISTRY_OVERLAY_SOURCE_MERGED" => Some(Self::Merged),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
