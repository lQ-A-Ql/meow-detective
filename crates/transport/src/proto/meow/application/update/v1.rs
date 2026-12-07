// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct UpdateRelease {
    #[prost(string, tag = "1")]
    pub version: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub notes: ::prost::alloc::string::String,
    #[prost(bool, tag = "3")]
    pub schema_compatible: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct UpdateInfo {
    #[prost(string, tag = "1")]
    pub current_version: ::prost::alloc::string::String,
    #[prost(bool, tag = "2")]
    pub configured: bool,
    #[prost(bool, tag = "3")]
    pub portable: bool,
    #[prost(message, optional, tag = "4")]
    pub available: ::core::option::Option<UpdateRelease>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct UpdateProgress {
    #[prost(enumeration = "UpdatePhase", tag = "1")]
    pub phase: i32,
    #[prost(uint64, tag = "2")]
    pub downloaded_bytes: u64,
    #[prost(uint64, optional, tag = "3")]
    pub total_bytes: ::core::option::Option<u64>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetUpdateInfoRequest {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CheckUpdateRequest {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct UpdateInfoResponse {
    #[prost(oneof = "update_info_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<update_info_response::Result>,
}
/// Nested message and enum types in `UpdateInfoResponse`.
pub mod update_info_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::UpdateInfo),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InstallUpdateRequest {
    #[prost(string, tag = "1")]
    pub version: ::prost::alloc::string::String,
    #[prost(uint32, tag = "2")]
    pub channel_id: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InstalledUpdate {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InstallUpdateResponse {
    #[prost(oneof = "install_update_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<install_update_response::Result>,
}
/// Nested message and enum types in `InstallUpdateResponse`.
pub mod install_update_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::InstalledUpdate),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum UpdatePhase {
    Unspecified = 0,
    Downloading = 1,
    Verifying = 2,
    Restarting = 3,
}
impl UpdatePhase {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            UpdatePhase::Unspecified => "UPDATE_PHASE_UNSPECIFIED",
            UpdatePhase::Downloading => "UPDATE_PHASE_DOWNLOADING",
            UpdatePhase::Verifying => "UPDATE_PHASE_VERIFYING",
            UpdatePhase::Restarting => "UPDATE_PHASE_RESTARTING",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "UPDATE_PHASE_UNSPECIFIED" => Some(Self::Unspecified),
            "UPDATE_PHASE_DOWNLOADING" => Some(Self::Downloading),
            "UPDATE_PHASE_VERIFYING" => Some(Self::Verifying),
            "UPDATE_PHASE_RESTARTING" => Some(Self::Restarting),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
