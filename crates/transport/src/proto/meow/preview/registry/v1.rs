// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryPreviewRequest {
    #[prost(string, tag = "1")]
    pub handle_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub key_path: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryValue {
    #[prost(string, tag = "1")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub value_type: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub decoded: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub raw_hex: ::prost::alloc::string::String,
    #[prost(uint32, tag = "5")]
    pub cell_offset: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryKey {
    #[prost(enumeration = "OverlaySource", tag = "1")]
    pub overlay_source: i32,
    #[prost(string, optional, tag = "2")]
    pub overlay_warning: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "3")]
    pub path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub name: ::prost::alloc::string::String,
    #[prost(uint32, tag = "5")]
    pub cell_offset: u32,
    #[prost(uint64, optional, tag = "6")]
    pub last_write_time: ::core::option::Option<u64>,
    #[prost(uint32, tag = "7")]
    pub subkey_count: u32,
    #[prost(uint32, tag = "8")]
    pub value_count: u32,
    #[prost(message, repeated, tag = "9")]
    pub values: ::prost::alloc::vec::Vec<RegistryValue>,
    #[prost(string, repeated, tag = "10")]
    pub subkeys: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "11")]
    pub binding: ::core::option::Option<super::super::super::evidence::v1::EvidenceBinding>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryPreviewResponse {
    #[prost(oneof = "registry_preview_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<registry_preview_response::Result>,
}
/// Nested message and enum types in `RegistryPreviewResponse`.
pub mod registry_preview_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::RegistryKey),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum OverlaySource {
    Unspecified = 0,
    Base = 1,
    Recovered = 2,
    Merged = 3,
}
impl OverlaySource {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            OverlaySource::Unspecified => "OVERLAY_SOURCE_UNSPECIFIED",
            OverlaySource::Base => "OVERLAY_SOURCE_BASE",
            OverlaySource::Recovered => "OVERLAY_SOURCE_RECOVERED",
            OverlaySource::Merged => "OVERLAY_SOURCE_MERGED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "OVERLAY_SOURCE_UNSPECIFIED" => Some(Self::Unspecified),
            "OVERLAY_SOURCE_BASE" => Some(Self::Base),
            "OVERLAY_SOURCE_RECOVERED" => Some(Self::Recovered),
            "OVERLAY_SOURCE_MERGED" => Some(Self::Merged),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
