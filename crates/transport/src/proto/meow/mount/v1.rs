// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MountImageRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
    #[prost(string, optional, tag = "4")]
    pub mount_point: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MountPhysicalImageRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MountRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub mount_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListMountsRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MountTarget {
    #[prost(string, tag = "1")]
    pub mount_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
    #[prost(string, tag = "4")]
    pub filesystem: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub mount_point: ::prost::alloc::string::String,
    #[prost(bool, tag = "6")]
    pub read_only: bool,
    #[prost(enumeration = "MountMode", tag = "7")]
    pub mode: i32,
    #[prost(string, optional, tag = "8")]
    pub physical_device_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub target_address: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MountStatus {
    #[prost(message, optional, tag = "1")]
    pub target: ::core::option::Option<MountTarget>,
    #[prost(enumeration = "MountState", tag = "2")]
    pub state: i32,
    #[prost(uint64, tag = "3")]
    pub active_handle_count: u64,
    #[prost(string, optional, tag = "4")]
    pub error: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MountStatuses {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<MountStatus>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MountResponse {
    #[prost(oneof = "mount_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<mount_response::Result>,
}
/// Nested message and enum types in `MountResponse`.
pub mod mount_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::MountStatus),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListMountsResponse {
    #[prost(oneof = "list_mounts_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<list_mounts_response::Result>,
}
/// Nested message and enum types in `ListMountsResponse`.
pub mod list_mounts_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::MountStatuses),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Unmounted {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct UnmountResponse {
    #[prost(oneof = "unmount_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<unmount_response::Result>,
}
/// Nested message and enum types in `UnmountResponse`.
pub mod unmount_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::Unmounted),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum MountMode {
    Unspecified = 0,
    LogicalPartition = 1,
    PhysicalDisk = 2,
}
impl MountMode {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            MountMode::Unspecified => "MOUNT_MODE_UNSPECIFIED",
            MountMode::LogicalPartition => "MOUNT_MODE_LOGICAL_PARTITION",
            MountMode::PhysicalDisk => "MOUNT_MODE_PHYSICAL_DISK",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "MOUNT_MODE_UNSPECIFIED" => Some(Self::Unspecified),
            "MOUNT_MODE_LOGICAL_PARTITION" => Some(Self::LogicalPartition),
            "MOUNT_MODE_PHYSICAL_DISK" => Some(Self::PhysicalDisk),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum MountState {
    Unspecified = 0,
    Preparing = 1,
    Mounted = 2,
    Unmounting = 3,
    Released = 4,
    Failed = 5,
}
impl MountState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            MountState::Unspecified => "MOUNT_STATE_UNSPECIFIED",
            MountState::Preparing => "MOUNT_STATE_PREPARING",
            MountState::Mounted => "MOUNT_STATE_MOUNTED",
            MountState::Unmounting => "MOUNT_STATE_UNMOUNTING",
            MountState::Released => "MOUNT_STATE_RELEASED",
            MountState::Failed => "MOUNT_STATE_FAILED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "MOUNT_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "MOUNT_STATE_PREPARING" => Some(Self::Preparing),
            "MOUNT_STATE_MOUNTED" => Some(Self::Mounted),
            "MOUNT_STATE_UNMOUNTING" => Some(Self::Unmounting),
            "MOUNT_STATE_RELEASED" => Some(Self::Released),
            "MOUNT_STATE_FAILED" => Some(Self::Failed),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
