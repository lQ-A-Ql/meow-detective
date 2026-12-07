// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetStorageRecoveryReportRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RepairStorageOperationRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub operation_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub reason: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StorageRecoveryItem {
    #[prost(string, tag = "1")]
    pub operation_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub source_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(enumeration = "StorageRecoveryDisposition", tag = "3")]
    pub disposition: i32,
    #[prost(string, optional, tag = "4")]
    pub state: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub detail: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StorageRecoveryReport {
    #[prost(enumeration = "StorageRecoveryDisposition", tag = "1")]
    pub disposition: i32,
    #[prost(message, repeated, tag = "2")]
    pub items: ::prost::alloc::vec::Vec<StorageRecoveryItem>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetStorageRecoveryReportResponse {
    #[prost(oneof = "get_storage_recovery_report_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_storage_recovery_report_response::Result>,
}
/// Nested message and enum types in `GetStorageRecoveryReportResponse`.
pub mod get_storage_recovery_report_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::StorageRecoveryReport),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RepairedStorageOperation {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RepairStorageOperationResponse {
    #[prost(oneof = "repair_storage_operation_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<repair_storage_operation_response::Result>,
}
/// Nested message and enum types in `RepairStorageOperationResponse`.
pub mod repair_storage_operation_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::RepairedStorageOperation),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum StorageRecoveryDisposition {
    Unspecified = 0,
    Ready = 1,
    RecoveryRequired = 2,
    RepairRequired = 3,
}
impl StorageRecoveryDisposition {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            StorageRecoveryDisposition::Unspecified => "STORAGE_RECOVERY_DISPOSITION_UNSPECIFIED",
            StorageRecoveryDisposition::Ready => "STORAGE_RECOVERY_DISPOSITION_READY",
            StorageRecoveryDisposition::RecoveryRequired => {
                "STORAGE_RECOVERY_DISPOSITION_RECOVERY_REQUIRED"
            }
            StorageRecoveryDisposition::RepairRequired => {
                "STORAGE_RECOVERY_DISPOSITION_REPAIR_REQUIRED"
            }
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "STORAGE_RECOVERY_DISPOSITION_UNSPECIFIED" => Some(Self::Unspecified),
            "STORAGE_RECOVERY_DISPOSITION_READY" => Some(Self::Ready),
            "STORAGE_RECOVERY_DISPOSITION_RECOVERY_REQUIRED" => Some(Self::RecoveryRequired),
            "STORAGE_RECOVERY_DISPOSITION_REPAIR_REQUIRED" => Some(Self::RepairRequired),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
