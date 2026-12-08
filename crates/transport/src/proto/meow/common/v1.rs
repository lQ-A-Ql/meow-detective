// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AttributeNull {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AttributeList {
    #[prost(message, repeated, tag = "1")]
    pub values: ::prost::alloc::vec::Vec<AttributeValue>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AttributeObject {
    #[prost(map = "string, message", tag = "1")]
    pub fields: ::std::collections::HashMap<::prost::alloc::string::String, AttributeValue>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AttributeValue {
    #[prost(oneof = "attribute_value::Value", tags = "1, 2, 3, 4, 5, 6, 7, 8")]
    pub value: ::core::option::Option<attribute_value::Value>,
}
/// Nested message and enum types in `AttributeValue`.
pub mod attribute_value {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Value {
        #[prost(message, tag = "1")]
        NullValue(super::AttributeNull),
        #[prost(string, tag = "2")]
        Text(::prost::alloc::string::String),
        #[prost(bool, tag = "3")]
        Boolean(bool),
        #[prost(uint64, tag = "4")]
        UnsignedInteger(u64),
        #[prost(sint64, tag = "5")]
        SignedInteger(i64),
        #[prost(double, tag = "6")]
        Real(f64),
        #[prost(message, tag = "7")]
        List(super::AttributeList),
        #[prost(message, tag = "8")]
        Object(super::AttributeObject),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RpcError {
    #[prost(enumeration = "ErrorCategory", tag = "1")]
    pub category: i32,
    #[prost(string, tag = "2")]
    pub code: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub message: ::prost::alloc::string::String,
    #[prost(bool, tag = "4")]
    pub retryable: bool,
    #[prost(message, optional, tag = "5")]
    pub details: ::core::option::Option<AttributeValue>,
    #[prost(string, optional, tag = "6")]
    pub suggestion: ::core::option::Option<::prost::alloc::string::String>,
}
/// Mirrors domain::error::ErrorCategory. Keep values stable; new categories append.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ErrorCategory {
    Unspecified = 0,
    Validation = 1,
    Unsupported = 2,
    Io = 3,
    Parser = 4,
    Security = 5,
    External = 6,
    Timeout = 7,
    Cancelled = 8,
    Internal = 9,
}
impl ErrorCategory {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ErrorCategory::Unspecified => "ERROR_CATEGORY_UNSPECIFIED",
            ErrorCategory::Validation => "ERROR_CATEGORY_VALIDATION",
            ErrorCategory::Unsupported => "ERROR_CATEGORY_UNSUPPORTED",
            ErrorCategory::Io => "ERROR_CATEGORY_IO",
            ErrorCategory::Parser => "ERROR_CATEGORY_PARSER",
            ErrorCategory::Security => "ERROR_CATEGORY_SECURITY",
            ErrorCategory::External => "ERROR_CATEGORY_EXTERNAL",
            ErrorCategory::Timeout => "ERROR_CATEGORY_TIMEOUT",
            ErrorCategory::Cancelled => "ERROR_CATEGORY_CANCELLED",
            ErrorCategory::Internal => "ERROR_CATEGORY_INTERNAL",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "ERROR_CATEGORY_UNSPECIFIED" => Some(Self::Unspecified),
            "ERROR_CATEGORY_VALIDATION" => Some(Self::Validation),
            "ERROR_CATEGORY_UNSUPPORTED" => Some(Self::Unsupported),
            "ERROR_CATEGORY_IO" => Some(Self::Io),
            "ERROR_CATEGORY_PARSER" => Some(Self::Parser),
            "ERROR_CATEGORY_SECURITY" => Some(Self::Security),
            "ERROR_CATEGORY_EXTERNAL" => Some(Self::External),
            "ERROR_CATEGORY_TIMEOUT" => Some(Self::Timeout),
            "ERROR_CATEGORY_CANCELLED" => Some(Self::Cancelled),
            "ERROR_CATEGORY_INTERNAL" => Some(Self::Internal),
            _ => None,
        }
    }
}
/// Case-scoped source revision. This is the wire form of domain SourceRevisionRef.
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceRevisionRef {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub source_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub revision: u64,
}
/// Acquisition identity bound to a source revision.
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceCaptureRef {
    #[prost(message, optional, tag = "1")]
    pub source: ::core::option::Option<SourceRevisionRef>,
    #[prost(string, tag = "2")]
    pub acquisition_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ResultOrigin {
    #[prost(string, tag = "1")]
    pub storage_generation: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub record_revision: u64,
    #[prost(enumeration = "ResultPublicationState", tag = "3")]
    pub publication: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ResultPublicationState {
    Unspecified = 0,
    Unconfirmed = 1,
    Confirmed = 2,
}
impl ResultPublicationState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ResultPublicationState::Unspecified => "RESULT_PUBLICATION_STATE_UNSPECIFIED",
            ResultPublicationState::Unconfirmed => "RESULT_PUBLICATION_STATE_UNCONFIRMED",
            ResultPublicationState::Confirmed => "RESULT_PUBLICATION_STATE_CONFIRMED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "RESULT_PUBLICATION_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "RESULT_PUBLICATION_STATE_UNCONFIRMED" => Some(Self::Unconfirmed),
            "RESULT_PUBLICATION_STATE_CONFIRMED" => Some(Self::Confirmed),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
