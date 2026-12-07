// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Options {
    #[prost(enumeration = "NetworkMode", tag = "1")]
    pub network_mode: i32,
    #[prost(bool, tag = "2")]
    pub clipboard: bool,
    #[prost(bool, tag = "3")]
    pub time_sync: bool,
    #[prost(uint32, tag = "4")]
    pub processor_count: u32,
    #[prost(uint32, tag = "5")]
    pub memory_mib: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PrepareRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub recovery_iso_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, tag = "4")]
    pub allow_direct_boot: bool,
    #[prost(message, optional, tag = "5")]
    pub options: ::core::option::Option<Options>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourcePartitionRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SessionRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListSessionsRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SessionPartitionRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BypassRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
    #[prost(uint32, tag = "4")]
    pub rid: u32,
    #[prost(enumeration = "BypassAction", tag = "5")]
    pub action: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxBypassRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
    #[prost(string, tag = "4")]
    pub username: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Install {
    #[prost(uint32, tag = "1")]
    pub partition_index: u32,
    #[prost(enumeration = "InstallPlatform", tag = "2")]
    pub platform: i32,
    #[prost(bool, tag = "3")]
    pub osdata_present: bool,
    #[prost(bool, tag = "4")]
    pub sam_present: bool,
    #[prost(bool, tag = "5")]
    pub utilman_bypass_available: bool,
    #[prost(bool, optional, tag = "6")]
    pub osdata_empty: ::core::option::Option<bool>,
    #[prost(string, optional, tag = "7")]
    pub os_release_pretty_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "8")]
    pub kernel_present: ::core::option::Option<bool>,
    #[prost(bool, optional, tag = "9")]
    pub fstab_present: ::core::option::Option<bool>,
    #[prost(string, repeated, tag = "10")]
    pub boot_risk_notes: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DirectNtfsVolume {
    #[prost(uint32, tag = "1")]
    pub bytes_per_sector: u32,
    #[prost(uint64, tag = "2")]
    pub logical_media_bytes: u64,
    #[prost(uint64, tag = "3")]
    pub declared_volume_bytes: u64,
    #[prost(uint64, optional, tag = "4")]
    pub verified_extent_bytes: ::core::option::Option<u64>,
    #[prost(string, tag = "5")]
    pub volume_serial: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Medium {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub kind: ::prost::alloc::string::String,
    #[prost(uint64, tag = "4")]
    pub source_revision: u64,
    #[prost(uint64, tag = "5")]
    pub logical_bytes: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MediaPlan {
    #[prost(message, repeated, tag = "1")]
    pub media: ::prost::alloc::vec::Vec<Medium>,
    #[prost(string, optional, tag = "2")]
    pub boot_data_source_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "3")]
    pub firmware: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "4")]
    pub blockers: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Preflight {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub media_plan: ::core::option::Option<MediaPlan>,
    #[prost(message, optional, tag = "3")]
    pub direct_volume: ::core::option::Option<DirectNtfsVolume>,
    #[prost(message, repeated, tag = "4")]
    pub installs: ::prost::alloc::vec::Vec<Install>,
    #[prost(enumeration = "BootRoute", tag = "5")]
    pub recommended_boot_route: i32,
    #[prost(bool, tag = "6")]
    pub maintenance_tool_available: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SessionStatus {
    #[prost(string, tag = "1")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(enumeration = "SessionState", tag = "3")]
    pub state: i32,
    #[prost(uint64, tag = "4")]
    pub logical_length: u64,
    #[prost(enumeration = "GuestPhase", tag = "5")]
    pub guest_phase: i32,
    #[prost(bool, tag = "6")]
    pub maintenance_media: bool,
    #[prost(string, optional, tag = "7")]
    pub error: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Sessions {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<SessionStatus>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BypassAccount {
    #[prost(uint32, tag = "1")]
    pub rid: u32,
    #[prost(string, tag = "2")]
    pub username: ::prost::alloc::string::String,
    #[prost(bool, tag = "3")]
    pub disabled: bool,
    #[prost(bool, tag = "4")]
    pub locked_out: bool,
    #[prost(bool, tag = "5")]
    pub has_password: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BypassAccounts {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<BypassAccount>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxAccount {
    #[prost(string, tag = "1")]
    pub username: ::prost::alloc::string::String,
    #[prost(bool, tag = "2")]
    pub has_password: bool,
    #[prost(bool, tag = "3")]
    pub locked: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxAccounts {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<LinuxAccount>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BypassResult {
    #[prost(string, tag = "1")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
    #[prost(uint32, tag = "4")]
    pub rid: u32,
    #[prost(string, tag = "5")]
    pub username: ::prost::alloc::string::String,
    #[prost(bool, tag = "6")]
    pub password_cleared: bool,
    #[prost(bool, tag = "7")]
    pub account_enabled: bool,
    #[prost(bool, tag = "8")]
    pub already_passwordless: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct OsdataCleanupResult {
    #[prost(string, tag = "1")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
    #[prost(enumeration = "OsdataCleanupState", tag = "4")]
    pub state: i32,
    #[prost(uint32, tag = "5")]
    pub edits_applied: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxBypassResult {
    #[prost(string, tag = "1")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
    #[prost(string, tag = "4")]
    pub username: ::prost::alloc::string::String,
    #[prost(bool, tag = "5")]
    pub password_set: bool,
    #[prost(bool, tag = "6")]
    pub already_configured: bool,
    #[prost(enumeration = "LinuxBypassStatus", tag = "7")]
    pub status: i32,
    #[prost(enumeration = "LinuxBypassMethod", tag = "8")]
    pub method: i32,
    #[prost(enumeration = "LinuxBypassBlocker", optional, tag = "9")]
    pub reason: ::core::option::Option<i32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxBypassInspection {
    #[prost(string, tag = "1")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub partition_index: u32,
    #[prost(string, tag = "4")]
    pub filesystem: ::prost::alloc::string::String,
    #[prost(bool, tag = "5")]
    pub volume_reflink_enabled: bool,
    #[prost(bool, optional, tag = "6")]
    pub target_inode_reflink: ::core::option::Option<bool>,
    #[prost(bool, tag = "7")]
    pub log_clean: bool,
    #[prost(enumeration = "LinuxBypassMethod", tag = "8")]
    pub recommended_method: i32,
    #[prost(enumeration = "LinuxBypassBlocker", repeated, tag = "9")]
    pub blockers: ::prost::alloc::vec::Vec<i32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EfiFallbackResult {
    #[prost(string, tag = "1")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub esp_partition_index: u32,
    #[prost(enumeration = "EfiFallbackStrategy", optional, tag = "4")]
    pub strategy: ::core::option::Option<i32>,
    #[prost(string, repeated, tag = "5")]
    pub files_written: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(bool, tag = "6")]
    pub already_present: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FsRepairItem {
    #[prost(uint32, tag = "1")]
    pub partition_index: u32,
    #[prost(enumeration = "FsVolumeState", tag = "2")]
    pub initial_state: i32,
    #[prost(enumeration = "FsVolumeState", tag = "3")]
    pub state: i32,
    #[prost(bool, tag = "4")]
    pub repaired: bool,
    #[prost(uint64, tag = "5")]
    pub log_bytes: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FsRepairResult {
    #[prost(string, tag = "1")]
    pub session_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "3")]
    pub items: ::prost::alloc::vec::Vec<FsRepairItem>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SessionResponse {
    #[prost(oneof = "session_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<session_response::Result>,
}
/// Nested message and enum types in `SessionResponse`.
pub mod session_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::SessionStatus),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListSessionsResponse {
    #[prost(oneof = "list_sessions_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<list_sessions_response::Result>,
}
/// Nested message and enum types in `ListSessionsResponse`.
pub mod list_sessions_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::Sessions),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PreflightResponse {
    #[prost(oneof = "preflight_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<preflight_response::Result>,
}
/// Nested message and enum types in `PreflightResponse`.
pub mod preflight_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::Preflight),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BypassAccountsResponse {
    #[prost(oneof = "bypass_accounts_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<bypass_accounts_response::Result>,
}
/// Nested message and enum types in `BypassAccountsResponse`.
pub mod bypass_accounts_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::BypassAccounts),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxAccountsResponse {
    #[prost(oneof = "linux_accounts_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<linux_accounts_response::Result>,
}
/// Nested message and enum types in `LinuxAccountsResponse`.
pub mod linux_accounts_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LinuxAccounts),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BypassResponse {
    #[prost(oneof = "bypass_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<bypass_response::Result>,
}
/// Nested message and enum types in `BypassResponse`.
pub mod bypass_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::BypassResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct OsdataCleanupResponse {
    #[prost(oneof = "osdata_cleanup_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<osdata_cleanup_response::Result>,
}
/// Nested message and enum types in `OsdataCleanupResponse`.
pub mod osdata_cleanup_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::OsdataCleanupResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxBypassResponse {
    #[prost(oneof = "linux_bypass_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<linux_bypass_response::Result>,
}
/// Nested message and enum types in `LinuxBypassResponse`.
pub mod linux_bypass_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LinuxBypassResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxBypassInspectionResponse {
    #[prost(oneof = "linux_bypass_inspection_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<linux_bypass_inspection_response::Result>,
}
/// Nested message and enum types in `LinuxBypassInspectionResponse`.
pub mod linux_bypass_inspection_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LinuxBypassInspection),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EfiFallbackResponse {
    #[prost(oneof = "efi_fallback_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<efi_fallback_response::Result>,
}
/// Nested message and enum types in `EfiFallbackResponse`.
pub mod efi_fallback_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::EfiFallbackResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FsRepairResponse {
    #[prost(oneof = "fs_repair_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<fs_repair_response::Result>,
}
/// Nested message and enum types in `FsRepairResponse`.
pub mod fs_repair_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::FsRepairResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum NetworkMode {
    Unspecified = 0,
    Off = 1,
    HostOnly = 2,
    Nat = 3,
    Bridged = 4,
}
impl NetworkMode {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            NetworkMode::Unspecified => "NETWORK_MODE_UNSPECIFIED",
            NetworkMode::Off => "NETWORK_MODE_OFF",
            NetworkMode::HostOnly => "NETWORK_MODE_HOST_ONLY",
            NetworkMode::Nat => "NETWORK_MODE_NAT",
            NetworkMode::Bridged => "NETWORK_MODE_BRIDGED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "NETWORK_MODE_UNSPECIFIED" => Some(Self::Unspecified),
            "NETWORK_MODE_OFF" => Some(Self::Off),
            "NETWORK_MODE_HOST_ONLY" => Some(Self::HostOnly),
            "NETWORK_MODE_NAT" => Some(Self::Nat),
            "NETWORK_MODE_BRIDGED" => Some(Self::Bridged),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum SessionState {
    Unspecified = 0,
    DescriptorReady = 1,
    Running = 2,
    Quiescing = 3,
    Released = 4,
    FailedCleanupPending = 5,
}
impl SessionState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            SessionState::Unspecified => "SESSION_STATE_UNSPECIFIED",
            SessionState::DescriptorReady => "SESSION_STATE_DESCRIPTOR_READY",
            SessionState::Running => "SESSION_STATE_RUNNING",
            SessionState::Quiescing => "SESSION_STATE_QUIESCING",
            SessionState::Released => "SESSION_STATE_RELEASED",
            SessionState::FailedCleanupPending => "SESSION_STATE_FAILED_CLEANUP_PENDING",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "SESSION_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "SESSION_STATE_DESCRIPTOR_READY" => Some(Self::DescriptorReady),
            "SESSION_STATE_RUNNING" => Some(Self::Running),
            "SESSION_STATE_QUIESCING" => Some(Self::Quiescing),
            "SESSION_STATE_RELEASED" => Some(Self::Released),
            "SESSION_STATE_FAILED_CLEANUP_PENDING" => Some(Self::FailedCleanupPending),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum GuestPhase {
    Unspecified = 0,
    Unknown = 1,
    Booting = 2,
    FilesystemMounted = 3,
}
impl GuestPhase {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            GuestPhase::Unspecified => "GUEST_PHASE_UNSPECIFIED",
            GuestPhase::Unknown => "GUEST_PHASE_UNKNOWN",
            GuestPhase::Booting => "GUEST_PHASE_BOOTING",
            GuestPhase::FilesystemMounted => "GUEST_PHASE_FILESYSTEM_MOUNTED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "GUEST_PHASE_UNSPECIFIED" => Some(Self::Unspecified),
            "GUEST_PHASE_UNKNOWN" => Some(Self::Unknown),
            "GUEST_PHASE_BOOTING" => Some(Self::Booting),
            "GUEST_PHASE_FILESYSTEM_MOUNTED" => Some(Self::FilesystemMounted),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum BootRoute {
    Unspecified = 0,
    RecoveryMedia = 1,
    DirectSystem = 2,
}
impl BootRoute {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            BootRoute::Unspecified => "BOOT_ROUTE_UNSPECIFIED",
            BootRoute::RecoveryMedia => "BOOT_ROUTE_RECOVERY_MEDIA",
            BootRoute::DirectSystem => "BOOT_ROUTE_DIRECT_SYSTEM",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "BOOT_ROUTE_UNSPECIFIED" => Some(Self::Unspecified),
            "BOOT_ROUTE_RECOVERY_MEDIA" => Some(Self::RecoveryMedia),
            "BOOT_ROUTE_DIRECT_SYSTEM" => Some(Self::DirectSystem),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum InstallPlatform {
    Unspecified = 0,
    Windows = 1,
    Linux = 2,
}
impl InstallPlatform {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            InstallPlatform::Unspecified => "INSTALL_PLATFORM_UNSPECIFIED",
            InstallPlatform::Windows => "INSTALL_PLATFORM_WINDOWS",
            InstallPlatform::Linux => "INSTALL_PLATFORM_LINUX",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "INSTALL_PLATFORM_UNSPECIFIED" => Some(Self::Unspecified),
            "INSTALL_PLATFORM_WINDOWS" => Some(Self::Windows),
            "INSTALL_PLATFORM_LINUX" => Some(Self::Linux),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum BypassAction {
    Unspecified = 0,
    ClearPassword = 1,
    EnableAndClearPassword = 2,
}
impl BypassAction {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            BypassAction::Unspecified => "BYPASS_ACTION_UNSPECIFIED",
            BypassAction::ClearPassword => "BYPASS_ACTION_CLEAR_PASSWORD",
            BypassAction::EnableAndClearPassword => "BYPASS_ACTION_ENABLE_AND_CLEAR_PASSWORD",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "BYPASS_ACTION_UNSPECIFIED" => Some(Self::Unspecified),
            "BYPASS_ACTION_CLEAR_PASSWORD" => Some(Self::ClearPassword),
            "BYPASS_ACTION_ENABLE_AND_CLEAR_PASSWORD" => Some(Self::EnableAndClearPassword),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum OsdataCleanupState {
    Unspecified = 0,
    Removed = 1,
    Absent = 2,
    RefusedNonEmpty = 3,
}
impl OsdataCleanupState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            OsdataCleanupState::Unspecified => "OSDATA_CLEANUP_STATE_UNSPECIFIED",
            OsdataCleanupState::Removed => "OSDATA_CLEANUP_STATE_REMOVED",
            OsdataCleanupState::Absent => "OSDATA_CLEANUP_STATE_ABSENT",
            OsdataCleanupState::RefusedNonEmpty => "OSDATA_CLEANUP_STATE_REFUSED_NON_EMPTY",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "OSDATA_CLEANUP_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "OSDATA_CLEANUP_STATE_REMOVED" => Some(Self::Removed),
            "OSDATA_CLEANUP_STATE_ABSENT" => Some(Self::Absent),
            "OSDATA_CLEANUP_STATE_REFUSED_NON_EMPTY" => Some(Self::RefusedNonEmpty),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum LinuxBypassStatus {
    Unspecified = 0,
    Applied = 1,
    Unavailable = 2,
}
impl LinuxBypassStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            LinuxBypassStatus::Unspecified => "LINUX_BYPASS_STATUS_UNSPECIFIED",
            LinuxBypassStatus::Applied => "LINUX_BYPASS_STATUS_APPLIED",
            LinuxBypassStatus::Unavailable => "LINUX_BYPASS_STATUS_UNAVAILABLE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "LINUX_BYPASS_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "LINUX_BYPASS_STATUS_APPLIED" => Some(Self::Applied),
            "LINUX_BYPASS_STATUS_UNAVAILABLE" => Some(Self::Unavailable),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum LinuxBypassMethod {
    Unspecified = 0,
    HostInPlace = 1,
    None = 2,
}
impl LinuxBypassMethod {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            LinuxBypassMethod::Unspecified => "LINUX_BYPASS_METHOD_UNSPECIFIED",
            LinuxBypassMethod::HostInPlace => "LINUX_BYPASS_METHOD_HOST_IN_PLACE",
            LinuxBypassMethod::None => "LINUX_BYPASS_METHOD_NONE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "LINUX_BYPASS_METHOD_UNSPECIFIED" => Some(Self::Unspecified),
            "LINUX_BYPASS_METHOD_HOST_IN_PLACE" => Some(Self::HostInPlace),
            "LINUX_BYPASS_METHOD_NONE" => Some(Self::None),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum LinuxBypassBlocker {
    Unspecified = 0,
    SharedExtents = 1,
    DirtyLog = 2,
    EncryptedVolume = 3,
    UnsupportedLayout = 4,
    AccountNotFound = 5,
    HashSchemeUnknown = 6,
}
impl LinuxBypassBlocker {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            LinuxBypassBlocker::Unspecified => "LINUX_BYPASS_BLOCKER_UNSPECIFIED",
            LinuxBypassBlocker::SharedExtents => "LINUX_BYPASS_BLOCKER_SHARED_EXTENTS",
            LinuxBypassBlocker::DirtyLog => "LINUX_BYPASS_BLOCKER_DIRTY_LOG",
            LinuxBypassBlocker::EncryptedVolume => "LINUX_BYPASS_BLOCKER_ENCRYPTED_VOLUME",
            LinuxBypassBlocker::UnsupportedLayout => "LINUX_BYPASS_BLOCKER_UNSUPPORTED_LAYOUT",
            LinuxBypassBlocker::AccountNotFound => "LINUX_BYPASS_BLOCKER_ACCOUNT_NOT_FOUND",
            LinuxBypassBlocker::HashSchemeUnknown => "LINUX_BYPASS_BLOCKER_HASH_SCHEME_UNKNOWN",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "LINUX_BYPASS_BLOCKER_UNSPECIFIED" => Some(Self::Unspecified),
            "LINUX_BYPASS_BLOCKER_SHARED_EXTENTS" => Some(Self::SharedExtents),
            "LINUX_BYPASS_BLOCKER_DIRTY_LOG" => Some(Self::DirtyLog),
            "LINUX_BYPASS_BLOCKER_ENCRYPTED_VOLUME" => Some(Self::EncryptedVolume),
            "LINUX_BYPASS_BLOCKER_UNSUPPORTED_LAYOUT" => Some(Self::UnsupportedLayout),
            "LINUX_BYPASS_BLOCKER_ACCOUNT_NOT_FOUND" => Some(Self::AccountNotFound),
            "LINUX_BYPASS_BLOCKER_HASH_SCHEME_UNKNOWN" => Some(Self::HashSchemeUnknown),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum EfiFallbackStrategy {
    Unspecified = 0,
    Shim = 1,
    Grub = 2,
    SystemdBoot = 3,
}
impl EfiFallbackStrategy {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            EfiFallbackStrategy::Unspecified => "EFI_FALLBACK_STRATEGY_UNSPECIFIED",
            EfiFallbackStrategy::Shim => "EFI_FALLBACK_STRATEGY_SHIM",
            EfiFallbackStrategy::Grub => "EFI_FALLBACK_STRATEGY_GRUB",
            EfiFallbackStrategy::SystemdBoot => "EFI_FALLBACK_STRATEGY_SYSTEMD_BOOT",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "EFI_FALLBACK_STRATEGY_UNSPECIFIED" => Some(Self::Unspecified),
            "EFI_FALLBACK_STRATEGY_SHIM" => Some(Self::Shim),
            "EFI_FALLBACK_STRATEGY_GRUB" => Some(Self::Grub),
            "EFI_FALLBACK_STRATEGY_SYSTEMD_BOOT" => Some(Self::SystemdBoot),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum FsVolumeState {
    Unspecified = 0,
    Clean = 1,
    Dirty = 2,
    Unsupported = 3,
}
impl FsVolumeState {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            FsVolumeState::Unspecified => "FS_VOLUME_STATE_UNSPECIFIED",
            FsVolumeState::Clean => "FS_VOLUME_STATE_CLEAN",
            FsVolumeState::Dirty => "FS_VOLUME_STATE_DIRTY",
            FsVolumeState::Unsupported => "FS_VOLUME_STATE_UNSUPPORTED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "FS_VOLUME_STATE_UNSPECIFIED" => Some(Self::Unspecified),
            "FS_VOLUME_STATE_CLEAN" => Some(Self::Clean),
            "FS_VOLUME_STATE_DIRTY" => Some(Self::Dirty),
            "FS_VOLUME_STATE_UNSUPPORTED" => Some(Self::Unsupported),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
