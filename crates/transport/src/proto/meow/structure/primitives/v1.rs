// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Empty {}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ByteRange {
    #[prost(uint64, tag = "1")]
    pub start: u64,
    #[prost(uint64, tag = "2")]
    pub length: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct VersionBoundary {
    #[prost(string, tag = "1")]
    pub adapter_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub native_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub native_value: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub witness_sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct VersionSelection {
    #[prost(oneof = "version_selection::Selection", tags = "1, 2, 3")]
    pub selection: ::core::option::Option<version_selection::Selection>,
}
/// Nested message and enum types in `VersionSelection`.
pub mod version_selection {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Selection {
        #[prost(message, tag = "1")]
        Current(super::Empty),
        #[prost(string, tag = "2")]
        ExactViewId(::prost::alloc::string::String),
        #[prost(message, tag = "3")]
        Historical(super::VersionBoundary),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum Goal {
    Unspecified = 0,
    Inventory = 1,
    NamespaceQuery = 2,
    RangeRead = 3,
    Export = 4,
    Analyze = 5,
    EventQuery = 6,
    HistoricalQuery = 7,
    DeepVerify = 8,
    RuntimeInspection = 9,
}
impl Goal {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            Goal::Unspecified => "GOAL_UNSPECIFIED",
            Goal::Inventory => "GOAL_INVENTORY",
            Goal::NamespaceQuery => "GOAL_NAMESPACE_QUERY",
            Goal::RangeRead => "GOAL_RANGE_READ",
            Goal::Export => "GOAL_EXPORT",
            Goal::Analyze => "GOAL_ANALYZE",
            Goal::EventQuery => "GOAL_EVENT_QUERY",
            Goal::HistoricalQuery => "GOAL_HISTORICAL_QUERY",
            Goal::DeepVerify => "GOAL_DEEP_VERIFY",
            Goal::RuntimeInspection => "GOAL_RUNTIME_INSPECTION",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "GOAL_UNSPECIFIED" => Some(Self::Unspecified),
            "GOAL_INVENTORY" => Some(Self::Inventory),
            "GOAL_NAMESPACE_QUERY" => Some(Self::NamespaceQuery),
            "GOAL_RANGE_READ" => Some(Self::RangeRead),
            "GOAL_EXPORT" => Some(Self::Export),
            "GOAL_ANALYZE" => Some(Self::Analyze),
            "GOAL_EVENT_QUERY" => Some(Self::EventQuery),
            "GOAL_HISTORICAL_QUERY" => Some(Self::HistoricalQuery),
            "GOAL_DEEP_VERIFY" => Some(Self::DeepVerify),
            "GOAL_RUNTIME_INSPECTION" => Some(Self::RuntimeInspection),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum CapabilityKind {
    Unspecified = 0,
    AcquiredBytes = 1,
    ContainerMetadata = 2,
    MemberMetadata = 3,
    BlockRange = 4,
    DeviceSet = 5,
    CommittedTree = 6,
    Namespace = 7,
    FileRange = 8,
    ObjectInventory = 9,
    ObjectRange = 10,
    KvInventory = 11,
    KeyRange = 12,
    LogFrames = 13,
    EventRange = 14,
    ResourceRecords = 15,
    RuntimeState = 16,
}
impl CapabilityKind {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            CapabilityKind::Unspecified => "CAPABILITY_KIND_UNSPECIFIED",
            CapabilityKind::AcquiredBytes => "CAPABILITY_KIND_ACQUIRED_BYTES",
            CapabilityKind::ContainerMetadata => "CAPABILITY_KIND_CONTAINER_METADATA",
            CapabilityKind::MemberMetadata => "CAPABILITY_KIND_MEMBER_METADATA",
            CapabilityKind::BlockRange => "CAPABILITY_KIND_BLOCK_RANGE",
            CapabilityKind::DeviceSet => "CAPABILITY_KIND_DEVICE_SET",
            CapabilityKind::CommittedTree => "CAPABILITY_KIND_COMMITTED_TREE",
            CapabilityKind::Namespace => "CAPABILITY_KIND_NAMESPACE",
            CapabilityKind::FileRange => "CAPABILITY_KIND_FILE_RANGE",
            CapabilityKind::ObjectInventory => "CAPABILITY_KIND_OBJECT_INVENTORY",
            CapabilityKind::ObjectRange => "CAPABILITY_KIND_OBJECT_RANGE",
            CapabilityKind::KvInventory => "CAPABILITY_KIND_KV_INVENTORY",
            CapabilityKind::KeyRange => "CAPABILITY_KIND_KEY_RANGE",
            CapabilityKind::LogFrames => "CAPABILITY_KIND_LOG_FRAMES",
            CapabilityKind::EventRange => "CAPABILITY_KIND_EVENT_RANGE",
            CapabilityKind::ResourceRecords => "CAPABILITY_KIND_RESOURCE_RECORDS",
            CapabilityKind::RuntimeState => "CAPABILITY_KIND_RUNTIME_STATE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "CAPABILITY_KIND_UNSPECIFIED" => Some(Self::Unspecified),
            "CAPABILITY_KIND_ACQUIRED_BYTES" => Some(Self::AcquiredBytes),
            "CAPABILITY_KIND_CONTAINER_METADATA" => Some(Self::ContainerMetadata),
            "CAPABILITY_KIND_MEMBER_METADATA" => Some(Self::MemberMetadata),
            "CAPABILITY_KIND_BLOCK_RANGE" => Some(Self::BlockRange),
            "CAPABILITY_KIND_DEVICE_SET" => Some(Self::DeviceSet),
            "CAPABILITY_KIND_COMMITTED_TREE" => Some(Self::CommittedTree),
            "CAPABILITY_KIND_NAMESPACE" => Some(Self::Namespace),
            "CAPABILITY_KIND_FILE_RANGE" => Some(Self::FileRange),
            "CAPABILITY_KIND_OBJECT_INVENTORY" => Some(Self::ObjectInventory),
            "CAPABILITY_KIND_OBJECT_RANGE" => Some(Self::ObjectRange),
            "CAPABILITY_KIND_KV_INVENTORY" => Some(Self::KvInventory),
            "CAPABILITY_KIND_KEY_RANGE" => Some(Self::KeyRange),
            "CAPABILITY_KIND_LOG_FRAMES" => Some(Self::LogFrames),
            "CAPABILITY_KIND_EVENT_RANGE" => Some(Self::EventRange),
            "CAPABILITY_KIND_RESOURCE_RECORDS" => Some(Self::ResourceRecords),
            "CAPABILITY_KIND_RUNTIME_STATE" => Some(Self::RuntimeState),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ReadPriority {
    Unspecified = 0,
    Interactive = 1,
    Normal = 2,
    Deferred = 3,
}
impl ReadPriority {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ReadPriority::Unspecified => "READ_PRIORITY_UNSPECIFIED",
            ReadPriority::Interactive => "READ_PRIORITY_INTERACTIVE",
            ReadPriority::Normal => "READ_PRIORITY_NORMAL",
            ReadPriority::Deferred => "READ_PRIORITY_DEFERRED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "READ_PRIORITY_UNSPECIFIED" => Some(Self::Unspecified),
            "READ_PRIORITY_INTERACTIVE" => Some(Self::Interactive),
            "READ_PRIORITY_NORMAL" => Some(Self::Normal),
            "READ_PRIORITY_DEFERRED" => Some(Self::Deferred),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
