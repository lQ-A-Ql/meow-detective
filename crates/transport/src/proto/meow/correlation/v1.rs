// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct JumpTarget {
    #[prost(string, tag = "1")]
    pub route: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub target_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub label: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub evidence_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Provenance {
    #[prost(string, tag = "1")]
    pub source_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub source_record_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_label: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "4")]
    pub producer: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub producer_version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(enumeration = "super::super::analysis::v1::GuaranteeLevel", tag = "6")]
    pub guarantee_level: i32,
    #[prost(string, repeated, tag = "7")]
    pub warning_summary: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Node {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(enumeration = "NodeKind", tag = "2")]
    pub kind: i32,
    #[prost(string, tag = "3")]
    pub title: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "4")]
    pub subtitle: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub source_object_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, tag = "6")]
    pub related_count: u32,
    #[prost(string, repeated, tag = "7")]
    pub badges: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "8")]
    pub jumps: ::prost::alloc::vec::Vec<JumpTarget>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Edge {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(enumeration = "EdgeKind", tag = "2")]
    pub kind: i32,
    #[prost(string, tag = "3")]
    pub from_node_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub to_node_id: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub summary: ::prost::alloc::string::String,
    #[prost(enumeration = "Confidence", tag = "6")]
    pub confidence: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Cluster {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub title: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub summary: ::prost::alloc::string::String,
    #[prost(enumeration = "Confidence", tag = "4")]
    pub confidence: i32,
    #[prost(string, repeated, tag = "5")]
    pub families: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub primary_file_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "7")]
    pub artifact_count: u32,
    #[prost(uint32, tag = "8")]
    pub timeline_count: u32,
    #[prost(string, repeated, tag = "9")]
    pub node_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "10")]
    pub edge_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "11")]
    pub provenance: ::prost::alloc::vec::Vec<Provenance>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Lead {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub title: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub summary: ::prost::alloc::string::String,
    #[prost(enumeration = "Confidence", tag = "4")]
    pub confidence: i32,
    #[prost(string, repeated, tag = "5")]
    pub families: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub primary_file_id: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "7")]
    pub supporting_node_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "8")]
    pub match_signals: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "9")]
    pub jumps: ::prost::alloc::vec::Vec<JumpTarget>,
    #[prost(message, repeated, tag = "10")]
    pub provenance: ::prost::alloc::vec::Vec<Provenance>,
    #[prost(string, repeated, tag = "11")]
    pub caveats: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CorrelationSnapshotRequest {
    #[prost(uint64, optional, tag = "1")]
    pub offset: ::core::option::Option<u64>,
    #[prost(uint32, optional, tag = "2")]
    pub limit: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CorrelationSnapshotPage {
    #[prost(string, tag = "1")]
    pub generated_at: ::prost::alloc::string::String,
    #[prost(uint32, tag = "2")]
    pub node_count: u32,
    #[prost(uint32, tag = "3")]
    pub edge_count: u32,
    #[prost(uint32, tag = "4")]
    pub cluster_count: u32,
    #[prost(uint32, tag = "5")]
    pub lead_count: u32,
    #[prost(message, repeated, tag = "6")]
    pub family_coverage:
        ::prost::alloc::vec::Vec<super::super::analysis::v1::CorrelationFamilyCoverage>,
    #[prost(uint64, tag = "7")]
    pub offset: u64,
    #[prost(uint32, tag = "8")]
    pub limit: u32,
    #[prost(bool, tag = "9")]
    pub has_more: bool,
    #[prost(uint64, optional, tag = "10")]
    pub next_offset: ::core::option::Option<u64>,
    #[prost(message, repeated, tag = "11")]
    pub nodes: ::prost::alloc::vec::Vec<Node>,
    #[prost(message, repeated, tag = "12")]
    pub edges: ::prost::alloc::vec::Vec<Edge>,
    #[prost(message, repeated, tag = "13")]
    pub clusters: ::prost::alloc::vec::Vec<Cluster>,
    #[prost(message, repeated, tag = "14")]
    pub leads: ::prost::alloc::vec::Vec<Lead>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum Confidence {
    Unspecified = 0,
    Direct = 1,
    Strong = 2,
    Weak = 3,
    Heuristic = 4,
}
impl Confidence {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            Confidence::Unspecified => "CONFIDENCE_UNSPECIFIED",
            Confidence::Direct => "CONFIDENCE_DIRECT",
            Confidence::Strong => "CONFIDENCE_STRONG",
            Confidence::Weak => "CONFIDENCE_WEAK",
            Confidence::Heuristic => "CONFIDENCE_HEURISTIC",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "CONFIDENCE_UNSPECIFIED" => Some(Self::Unspecified),
            "CONFIDENCE_DIRECT" => Some(Self::Direct),
            "CONFIDENCE_STRONG" => Some(Self::Strong),
            "CONFIDENCE_WEAK" => Some(Self::Weak),
            "CONFIDENCE_HEURISTIC" => Some(Self::Heuristic),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum NodeKind {
    Unspecified = 0,
    File = 1,
    Artifact = 2,
    TimelineEvent = 3,
}
impl NodeKind {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            NodeKind::Unspecified => "NODE_KIND_UNSPECIFIED",
            NodeKind::File => "NODE_KIND_FILE",
            NodeKind::Artifact => "NODE_KIND_ARTIFACT",
            NodeKind::TimelineEvent => "NODE_KIND_TIMELINE_EVENT",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "NODE_KIND_UNSPECIFIED" => Some(Self::Unspecified),
            "NODE_KIND_FILE" => Some(Self::File),
            "NODE_KIND_ARTIFACT" => Some(Self::Artifact),
            "NODE_KIND_TIMELINE_EVENT" => Some(Self::TimelineEvent),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum EdgeKind {
    Unspecified = 0,
    SourceReference = 1,
    SharedSourceObject = 2,
    TemporalContext = 3,
    PathMatch = 4,
    NameMatch = 5,
    RecoveredOriginalPath = 6,
}
impl EdgeKind {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            EdgeKind::Unspecified => "EDGE_KIND_UNSPECIFIED",
            EdgeKind::SourceReference => "EDGE_KIND_SOURCE_REFERENCE",
            EdgeKind::SharedSourceObject => "EDGE_KIND_SHARED_SOURCE_OBJECT",
            EdgeKind::TemporalContext => "EDGE_KIND_TEMPORAL_CONTEXT",
            EdgeKind::PathMatch => "EDGE_KIND_PATH_MATCH",
            EdgeKind::NameMatch => "EDGE_KIND_NAME_MATCH",
            EdgeKind::RecoveredOriginalPath => "EDGE_KIND_RECOVERED_ORIGINAL_PATH",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "EDGE_KIND_UNSPECIFIED" => Some(Self::Unspecified),
            "EDGE_KIND_SOURCE_REFERENCE" => Some(Self::SourceReference),
            "EDGE_KIND_SHARED_SOURCE_OBJECT" => Some(Self::SharedSourceObject),
            "EDGE_KIND_TEMPORAL_CONTEXT" => Some(Self::TemporalContext),
            "EDGE_KIND_PATH_MATCH" => Some(Self::PathMatch),
            "EDGE_KIND_NAME_MATCH" => Some(Self::NameMatch),
            "EDGE_KIND_RECOVERED_ORIGINAL_PATH" => Some(Self::RecoveredOriginalPath),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
