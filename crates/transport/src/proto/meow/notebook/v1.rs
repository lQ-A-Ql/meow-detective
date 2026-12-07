// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Entry {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub parent_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "4")]
    pub author: ::prost::alloc::string::String,
    #[prost(enumeration = "EntryType", tag = "5")]
    pub entry_type: i32,
    #[prost(string, tag = "6")]
    pub title: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub body_markdown: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "8")]
    pub tags: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(enumeration = "EntryStatus", tag = "9")]
    pub status: i32,
    #[prost(string, tag = "10")]
    pub created_at: ::prost::alloc::string::String,
    #[prost(string, tag = "11")]
    pub updated_at: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CreateEntryRequest {
    #[prost(string, tag = "1")]
    pub author: ::prost::alloc::string::String,
    #[prost(enumeration = "EntryType", tag = "2")]
    pub entry_type: i32,
    #[prost(string, tag = "3")]
    pub title: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub body_markdown: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "5")]
    pub tags: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(enumeration = "EntryStatus", tag = "6")]
    pub status: i32,
    #[prost(string, optional, tag = "7")]
    pub parent_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "8")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct UpdateEntryRequest {
    #[prost(string, tag = "1")]
    pub entry_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub title: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub body_markdown: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "4")]
    pub tags: ::core::option::Option<StringList>,
    #[prost(enumeration = "EntryStatus", optional, tag = "5")]
    pub status: ::core::option::Option<i32>,
    #[prost(string, tag = "6")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StringList {
    #[prost(string, repeated, tag = "1")]
    pub values: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListEntriesRequest {
    #[prost(enumeration = "EntryType", optional, tag = "1")]
    pub entry_type: ::core::option::Option<i32>,
    #[prost(enumeration = "EntryStatus", optional, tag = "2")]
    pub status: ::core::option::Option<i32>,
    #[prost(string, repeated, tag = "3")]
    pub tags: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub search: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "5")]
    pub limit: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "8")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "7")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EntryList {
    #[prost(message, repeated, tag = "1")]
    pub entries: ::prost::alloc::vec::Vec<Entry>,
    #[prost(string, optional, tag = "2")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EntryRequest {
    #[prost(string, tag = "1")]
    pub entry_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(uint32, optional, tag = "3")]
    pub limit: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "4")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EntryResponse {
    #[prost(oneof = "entry_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<entry_response::Result>,
}
/// Nested message and enum types in `EntryResponse`.
pub mod entry_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::Entry),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EntryListResponse {
    #[prost(oneof = "entry_list_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<entry_list_response::Result>,
}
/// Nested message and enum types in `EntryListResponse`.
pub mod entry_list_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::EntryList),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum EntryType {
    Unspecified = 0,
    Observation = 1,
    Hypothesis = 2,
    Finding = 3,
    ActionItem = 4,
    Conclusion = 5,
}
impl EntryType {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            EntryType::Unspecified => "ENTRY_TYPE_UNSPECIFIED",
            EntryType::Observation => "ENTRY_TYPE_OBSERVATION",
            EntryType::Hypothesis => "ENTRY_TYPE_HYPOTHESIS",
            EntryType::Finding => "ENTRY_TYPE_FINDING",
            EntryType::ActionItem => "ENTRY_TYPE_ACTION_ITEM",
            EntryType::Conclusion => "ENTRY_TYPE_CONCLUSION",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "ENTRY_TYPE_UNSPECIFIED" => Some(Self::Unspecified),
            "ENTRY_TYPE_OBSERVATION" => Some(Self::Observation),
            "ENTRY_TYPE_HYPOTHESIS" => Some(Self::Hypothesis),
            "ENTRY_TYPE_FINDING" => Some(Self::Finding),
            "ENTRY_TYPE_ACTION_ITEM" => Some(Self::ActionItem),
            "ENTRY_TYPE_CONCLUSION" => Some(Self::Conclusion),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum EntryStatus {
    Unspecified = 0,
    Draft = 1,
    Reviewed = 2,
    Final = 3,
}
impl EntryStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            EntryStatus::Unspecified => "ENTRY_STATUS_UNSPECIFIED",
            EntryStatus::Draft => "ENTRY_STATUS_DRAFT",
            EntryStatus::Reviewed => "ENTRY_STATUS_REVIEWED",
            EntryStatus::Final => "ENTRY_STATUS_FINAL",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "ENTRY_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "ENTRY_STATUS_DRAFT" => Some(Self::Draft),
            "ENTRY_STATUS_REVIEWED" => Some(Self::Reviewed),
            "ENTRY_STATUS_FINAL" => Some(Self::Final),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
