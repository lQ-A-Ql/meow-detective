// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BtrfsVersion {
    #[prost(string, tag = "1")]
    pub fsid: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub generation: u64,
    #[prost(uint64, tag = "3")]
    pub device_count: u64,
    #[prost(string, tag = "4")]
    pub mapping_sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LvmCommittedVersion {
    #[prost(string, tag = "1")]
    pub vg_uuid: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub seqno: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MdVersion {
    #[prost(enumeration = "MdMetadataVersion", tag = "1")]
    pub metadata_version: i32,
    #[prost(uint64, tag = "2")]
    pub events: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CephRbdVersion {
    #[prost(string, tag = "1")]
    pub image_id: ::prost::alloc::string::String,
    #[prost(int64, tag = "2")]
    pub pool_id: i64,
    #[prost(uint64, optional, tag = "3")]
    pub snapshot_id: ::core::option::Option<u64>,
    #[prost(string, tag = "4")]
    pub lineage_sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CephFsVersion {
    #[prost(int64, tag = "1")]
    pub filesystem_id: i64,
    #[prost(uint32, tag = "2")]
    pub fsmap_epoch: u32,
    #[prost(uint32, tag = "3")]
    pub mdsmap_epoch: u32,
    #[prost(string, tag = "4")]
    pub namespace_input_sha256: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub journal_boundary_sha256: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeVersion {
    #[prost(oneof = "native_version::Version", tags = "1, 2, 3, 4, 5, 6")]
    pub version: ::core::option::Option<native_version::Version>,
}
/// Nested message and enum types in `NativeVersion`.
pub mod native_version {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Version {
        #[prost(message, tag = "1")]
        Btrfs(super::BtrfsVersion),
        #[prost(message, tag = "2")]
        LvmLabel(super::super::super::primitives::v1::Empty),
        #[prost(message, tag = "3")]
        LvmCommitted(super::LvmCommittedVersion),
        #[prost(message, tag = "4")]
        Md(super::MdVersion),
        #[prost(message, tag = "5")]
        CephRbd(super::CephRbdVersion),
        #[prost(message, tag = "6")]
        CephFs(super::CephFsVersion),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeMapping {
    #[prost(string, tag = "1")]
    pub view_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub adapter_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub adapter_version: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub mapping_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub version_witness_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub object_version: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "7")]
    pub native_versions: ::prost::alloc::vec::Vec<NativeVersion>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeAlgorithm {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub version: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub parameters_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub version_witness_sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct OperationInput {
    #[prost(string, tag = "1")]
    pub operation_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub role: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub range: ::core::option::Option<super::super::primitives::v1::ByteRange>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BackingVersion {
    #[prost(message, optional, tag = "1")]
    pub capture: ::core::option::Option<super::super::super::common::v1::SourceCaptureRef>,
    #[prost(string, tag = "2")]
    pub instance_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub content_manifest_sha256: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "4")]
    pub change_token: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadBackingRange {
    #[prost(message, optional, tag = "1")]
    pub backing: ::core::option::Option<BackingVersion>,
    #[prost(message, optional, tag = "2")]
    pub range: ::core::option::Option<super::super::primitives::v1::ByteRange>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeRange {
    #[prost(message, optional, tag = "1")]
    pub capture: ::core::option::Option<super::super::super::common::v1::SourceCaptureRef>,
    #[prost(message, optional, tag = "2")]
    pub mapping: ::core::option::Option<NativeMapping>,
    #[prost(message, optional, tag = "3")]
    pub range: ::core::option::Option<super::super::primitives::v1::ByteRange>,
    #[prost(uint64, tag = "4")]
    pub page_bytes: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Window {
    #[prost(message, optional, tag = "1")]
    pub input: ::core::option::Option<OperationInput>,
    #[prost(message, optional, tag = "2")]
    pub output_range: ::core::option::Option<super::super::primitives::v1::ByteRange>,
    #[prost(message, optional, tag = "3")]
    pub mapping: ::core::option::Option<NativeMapping>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MappedInputs {
    #[prost(message, optional, tag = "1")]
    pub mapping: ::core::option::Option<NativeMapping>,
    #[prost(message, repeated, tag = "2")]
    pub inputs: ::prost::alloc::vec::Vec<OperationInput>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SelectReplica {
    #[prost(message, optional, tag = "1")]
    pub selected: ::core::option::Option<OperationInput>,
    #[prost(string, tag = "2")]
    pub witness_sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RecoverRange {
    #[prost(message, repeated, tag = "1")]
    pub helpers: ::prost::alloc::vec::Vec<OperationInput>,
    #[prost(message, optional, tag = "2")]
    pub algorithm: ::core::option::Option<NativeAlgorithm>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeReplicaComparison {
    #[prost(message, optional, tag = "1")]
    pub mapping: ::core::option::Option<NativeMapping>,
    #[prost(message, repeated, tag = "2")]
    pub copies: ::prost::alloc::vec::Vec<OperationInput>,
    #[prost(message, optional, tag = "3")]
    pub algorithm: ::core::option::Option<NativeAlgorithm>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeRecovery {
    #[prost(message, optional, tag = "1")]
    pub mapping: ::core::option::Option<NativeMapping>,
    #[prost(message, optional, tag = "2")]
    pub direct: ::core::option::Option<OperationInput>,
    #[prost(message, repeated, tag = "3")]
    pub helpers: ::prost::alloc::vec::Vec<OperationInput>,
    #[prost(message, optional, tag = "4")]
    pub algorithm: ::core::option::Option<NativeAlgorithm>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeZero {
    #[prost(message, optional, tag = "1")]
    pub mapping: ::core::option::Option<NativeMapping>,
    #[prost(message, optional, tag = "2")]
    pub range: ::core::option::Option<super::super::primitives::v1::ByteRange>,
    #[prost(enumeration = "NativeZeroReason", tag = "3")]
    pub reason: i32,
    #[prost(string, tag = "4")]
    pub evidence_sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DecodeContent {
    #[prost(message, repeated, tag = "1")]
    pub inputs: ::prost::alloc::vec::Vec<OperationInput>,
    #[prost(message, optional, tag = "2")]
    pub codec: ::core::option::Option<NativeAlgorithm>,
    #[prost(string, tag = "3")]
    pub transform_identity: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ApplyOverlay {
    #[prost(message, repeated, tag = "1")]
    pub ordered_layers: ::prost::alloc::vec::Vec<OperationInput>,
    #[prost(message, optional, tag = "2")]
    pub algorithm: ::core::option::Option<NativeAlgorithm>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LookupNamespace {
    #[prost(string, tag = "1")]
    pub namespace_snapshot: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub native_id: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "3")]
    pub inputs: ::prost::alloc::vec::Vec<OperationInput>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct VerifyUnit {
    #[prost(message, optional, tag = "1")]
    pub input: ::core::option::Option<OperationInput>,
    #[prost(enumeration = "ReadVerification", tag = "2")]
    pub method: i32,
    #[prost(string, optional, tag = "3")]
    pub expected_sha256: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadOperation {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub view_id: ::prost::alloc::string::String,
    #[prost(enumeration = "AddressSpace", tag = "3")]
    pub output_space: i32,
    #[prost(message, optional, tag = "4")]
    pub output_range: ::core::option::Option<super::super::primitives::v1::ByteRange>,
    #[prost(
        oneof = "read_operation::Operation",
        tags = "5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19"
    )]
    pub operation: ::core::option::Option<read_operation::Operation>,
}
/// Nested message and enum types in `ReadOperation`.
pub mod read_operation {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Operation {
        #[prost(message, tag = "5")]
        ReadBackingRange(super::ReadBackingRange),
        #[prost(message, tag = "6")]
        NativeRange(super::NativeRange),
        #[prost(message, tag = "7")]
        Window(super::Window),
        #[prost(message, tag = "8")]
        MapExtents(super::MappedInputs),
        #[prost(message, tag = "9")]
        Interleave(super::MappedInputs),
        #[prost(message, tag = "10")]
        SelectReplica(super::SelectReplica),
        #[prost(message, tag = "11")]
        RecoverRange(super::RecoverRange),
        #[prost(message, tag = "12")]
        NativeReplicaComparison(super::NativeReplicaComparison),
        #[prost(message, tag = "13")]
        NativeRecovery(super::NativeRecovery),
        #[prost(message, tag = "14")]
        NativeZero(super::NativeZero),
        #[prost(message, tag = "15")]
        ResolveReference(super::MappedInputs),
        #[prost(message, tag = "16")]
        DecodeContent(super::DecodeContent),
        #[prost(message, tag = "17")]
        ApplyOverlay(super::ApplyOverlay),
        #[prost(message, tag = "18")]
        LookupNamespace(super::LookupNamespace),
        #[prost(message, tag = "19")]
        VerifyUnit(super::VerifyUnit),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadOperationPlan {
    #[prost(string, tag = "1")]
    pub view_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub target_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub root_operation_id: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "4")]
    pub operations: ::prost::alloc::vec::Vec<ReadOperation>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum AddressSpace {
    Unspecified = 0,
    PhysicalByte = 1,
    LogicalBlock = 2,
    File = 3,
    Object = 4,
    Key = 5,
    Namespace = 6,
    Event = 7,
    RuntimeState = 8,
}
impl AddressSpace {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            AddressSpace::Unspecified => "ADDRESS_SPACE_UNSPECIFIED",
            AddressSpace::PhysicalByte => "ADDRESS_SPACE_PHYSICAL_BYTE",
            AddressSpace::LogicalBlock => "ADDRESS_SPACE_LOGICAL_BLOCK",
            AddressSpace::File => "ADDRESS_SPACE_FILE",
            AddressSpace::Object => "ADDRESS_SPACE_OBJECT",
            AddressSpace::Key => "ADDRESS_SPACE_KEY",
            AddressSpace::Namespace => "ADDRESS_SPACE_NAMESPACE",
            AddressSpace::Event => "ADDRESS_SPACE_EVENT",
            AddressSpace::RuntimeState => "ADDRESS_SPACE_RUNTIME_STATE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "ADDRESS_SPACE_UNSPECIFIED" => Some(Self::Unspecified),
            "ADDRESS_SPACE_PHYSICAL_BYTE" => Some(Self::PhysicalByte),
            "ADDRESS_SPACE_LOGICAL_BLOCK" => Some(Self::LogicalBlock),
            "ADDRESS_SPACE_FILE" => Some(Self::File),
            "ADDRESS_SPACE_OBJECT" => Some(Self::Object),
            "ADDRESS_SPACE_KEY" => Some(Self::Key),
            "ADDRESS_SPACE_NAMESPACE" => Some(Self::Namespace),
            "ADDRESS_SPACE_EVENT" => Some(Self::Event),
            "ADDRESS_SPACE_RUNTIME_STATE" => Some(Self::RuntimeState),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ReadVerification {
    Unspecified = 0,
    ContentDigest = 1,
    NativeChecksum = 2,
    RangeCoverage = 3,
}
impl ReadVerification {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ReadVerification::Unspecified => "READ_VERIFICATION_UNSPECIFIED",
            ReadVerification::ContentDigest => "READ_VERIFICATION_CONTENT_DIGEST",
            ReadVerification::NativeChecksum => "READ_VERIFICATION_NATIVE_CHECKSUM",
            ReadVerification::RangeCoverage => "READ_VERIFICATION_RANGE_COVERAGE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "READ_VERIFICATION_UNSPECIFIED" => Some(Self::Unspecified),
            "READ_VERIFICATION_CONTENT_DIGEST" => Some(Self::ContentDigest),
            "READ_VERIFICATION_NATIVE_CHECKSUM" => Some(Self::NativeChecksum),
            "READ_VERIFICATION_RANGE_COVERAGE" => Some(Self::RangeCoverage),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum MdMetadataVersion {
    Unspecified = 0,
    V090 = 1,
    V10 = 2,
    V11 = 3,
    V12 = 4,
}
impl MdMetadataVersion {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            MdMetadataVersion::Unspecified => "MD_METADATA_VERSION_UNSPECIFIED",
            MdMetadataVersion::V090 => "MD_METADATA_VERSION_V0_90",
            MdMetadataVersion::V10 => "MD_METADATA_VERSION_V1_0",
            MdMetadataVersion::V11 => "MD_METADATA_VERSION_V1_1",
            MdMetadataVersion::V12 => "MD_METADATA_VERSION_V1_2",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "MD_METADATA_VERSION_UNSPECIFIED" => Some(Self::Unspecified),
            "MD_METADATA_VERSION_V0_90" => Some(Self::V090),
            "MD_METADATA_VERSION_V1_0" => Some(Self::V10),
            "MD_METADATA_VERSION_V1_1" => Some(Self::V11),
            "MD_METADATA_VERSION_V1_2" => Some(Self::V12),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum NativeZeroReason {
    Unspecified = 0,
    UnmappedThinBlock = 1,
}
impl NativeZeroReason {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            NativeZeroReason::Unspecified => "NATIVE_ZERO_REASON_UNSPECIFIED",
            NativeZeroReason::UnmappedThinBlock => "NATIVE_ZERO_REASON_UNMAPPED_THIN_BLOCK",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "NATIVE_ZERO_REASON_UNSPECIFIED" => Some(Self::Unspecified),
            "NATIVE_ZERO_REASON_UNMAPPED_THIN_BLOCK" => Some(Self::UnmappedThinBlock),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
