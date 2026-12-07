// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Method {
    #[prost(enumeration = "MethodKind", tag = "1")]
    pub method: i32,
    #[prost(double, optional, tag = "2")]
    pub estimate: ::core::option::Option<f64>,
    #[prost(double, optional, tag = "3")]
    pub score: ::core::option::Option<f64>,
    #[prost(uint64, tag = "4")]
    pub samples: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Assessment {
    #[prost(double, optional, tag = "1")]
    pub score: ::core::option::Option<f64>,
    #[prost(enumeration = "Band", tag = "2")]
    pub band: i32,
    #[prost(uint32, tag = "3")]
    pub methods_used: u32,
    #[prost(message, repeated, tag = "4")]
    pub methods: ::prost::alloc::vec::Vec<Method>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Plane {
    #[prost(string, tag = "1")]
    pub plane: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub samples: u64,
    #[prost(uint32, tag = "3")]
    pub unique_values: u32,
    #[prost(message, optional, tag = "4")]
    pub assessment: ::core::option::Option<Assessment>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Block {
    #[prost(uint32, tag = "1")]
    pub x: u32,
    #[prost(uint32, tag = "2")]
    pub y: u32,
    #[prost(uint32, tag = "3")]
    pub width: u32,
    #[prost(uint32, tag = "4")]
    pub height: u32,
    #[prost(string, tag = "5")]
    pub plane: ::prost::alloc::string::String,
    #[prost(double, tag = "6")]
    pub score: f64,
    #[prost(enumeration = "Band", tag = "7")]
    pub band: i32,
    #[prost(uint32, tag = "8")]
    pub methods_used: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Warning {
    #[prost(string, tag = "1")]
    pub code: ::prost::alloc::string::String,
    #[prost(enumeration = "super::super::image::v1::IssueSeverity", tag = "2")]
    pub severity: i32,
    #[prost(string, tag = "3")]
    pub message: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ImageSteg {
    #[prost(enumeration = "Status", tag = "1")]
    pub status: i32,
    #[prost(string, optional, tag = "2")]
    pub format: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "3")]
    pub width: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    pub height: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "5")]
    pub reason: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "6")]
    pub global: ::core::option::Option<Assessment>,
    #[prost(string, optional, tag = "7")]
    pub dominant_plane: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "8")]
    pub planes: ::prost::alloc::vec::Vec<Plane>,
    #[prost(message, repeated, tag = "9")]
    pub blocks: ::prost::alloc::vec::Vec<Block>,
    #[prost(uint32, tag = "10")]
    pub blocks_scored: u32,
    #[prost(uint32, tag = "11")]
    pub blocks_total: u32,
    #[prost(message, repeated, tag = "12")]
    pub warnings: ::prost::alloc::vec::Vec<Warning>,
    #[prost(message, optional, tag = "13")]
    pub binding: ::core::option::Option<super::super::super::evidence::v1::EvidenceBinding>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ImageStegResponse {
    #[prost(oneof = "image_steg_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<image_steg_response::Result>,
}
/// Nested message and enum types in `ImageStegResponse`.
pub mod image_steg_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ImageSteg),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum Status {
    Unspecified = 0,
    Completed = 1,
    Unsupported = 2,
    Oversized = 3,
    Corrupt = 4,
}
impl Status {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            Status::Unspecified => "STATUS_UNSPECIFIED",
            Status::Completed => "STATUS_COMPLETED",
            Status::Unsupported => "STATUS_UNSUPPORTED",
            Status::Oversized => "STATUS_OVERSIZED",
            Status::Corrupt => "STATUS_CORRUPT",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "STATUS_COMPLETED" => Some(Self::Completed),
            "STATUS_UNSUPPORTED" => Some(Self::Unsupported),
            "STATUS_OVERSIZED" => Some(Self::Oversized),
            "STATUS_CORRUPT" => Some(Self::Corrupt),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum Band {
    Unspecified = 0,
    Low = 1,
    Medium = 2,
    High = 3,
    Inconclusive = 4,
}
impl Band {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            Band::Unspecified => "BAND_UNSPECIFIED",
            Band::Low => "BAND_LOW",
            Band::Medium => "BAND_MEDIUM",
            Band::High => "BAND_HIGH",
            Band::Inconclusive => "BAND_INCONCLUSIVE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "BAND_UNSPECIFIED" => Some(Self::Unspecified),
            "BAND_LOW" => Some(Self::Low),
            "BAND_MEDIUM" => Some(Self::Medium),
            "BAND_HIGH" => Some(Self::High),
            "BAND_INCONCLUSIVE" => Some(Self::Inconclusive),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum MethodKind {
    Unspecified = 0,
    ChiSquare = 1,
    Rs = 2,
    Spa = 3,
}
impl MethodKind {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            MethodKind::Unspecified => "METHOD_KIND_UNSPECIFIED",
            MethodKind::ChiSquare => "METHOD_KIND_CHI_SQUARE",
            MethodKind::Rs => "METHOD_KIND_RS",
            MethodKind::Spa => "METHOD_KIND_SPA",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "METHOD_KIND_UNSPECIFIED" => Some(Self::Unspecified),
            "METHOD_KIND_CHI_SQUARE" => Some(Self::ChiSquare),
            "METHOD_KIND_RS" => Some(Self::Rs),
            "METHOD_KIND_SPA" => Some(Self::Spa),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
