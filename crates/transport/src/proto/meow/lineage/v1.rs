// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadLineageRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub subject: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
    #[prost(enumeration = "Direction", tag = "3")]
    pub direction: i32,
    #[prost(string, repeated, tag = "4")]
    pub relations: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(uint32, tag = "5")]
    pub max_depth: u32,
    #[prost(uint32, tag = "6")]
    pub max_nodes: u32,
    #[prost(uint32, tag = "7")]
    pub max_edges: u32,
    #[prost(uint32, tag = "8")]
    pub page_size: u32,
    #[prost(uint32, tag = "9")]
    pub page_bytes: u32,
    #[prost(bool, tag = "10")]
    pub include_execution: bool,
    #[prost(string, optional, tag = "11")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReferenceSummary {
    #[prost(string, tag = "1")]
    pub reference_json: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "4")]
    pub source_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "5")]
    pub revision: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "6")]
    pub generation: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "7")]
    pub local_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub observation_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub object_version_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub assertion_version_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "11")]
    pub receipt_id: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Range {
    #[prost(uint64, tag = "1")]
    pub start: u64,
    #[prost(uint64, tag = "2")]
    pub length: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Scope {
    #[prost(string, tag = "1")]
    pub space: ::prost::alloc::string::String,
    #[prost(uint64, optional, tag = "2")]
    pub target_size: ::core::option::Option<u64>,
    #[prost(message, repeated, tag = "3")]
    pub ranges: ::prost::alloc::vec::Vec<Range>,
    #[prost(string, optional, tag = "4")]
    pub name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub selector_sha256: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Gap {
    #[prost(message, optional, tag = "1")]
    pub subject: ::core::option::Option<ReferenceSummary>,
    #[prost(string, tag = "2")]
    pub reason: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Availability {
    #[prost(bool, tag = "1")]
    pub available: bool,
    #[prost(message, repeated, tag = "2")]
    pub gaps: ::prost::alloc::vec::Vec<Gap>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NodeSummary {
    #[prost(message, optional, tag = "1")]
    pub reference: ::core::option::Option<ReferenceSummary>,
    #[prost(message, optional, tag = "2")]
    pub availability: ::core::option::Option<Availability>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FactSummary {
    #[prost(message, optional, tag = "1")]
    pub subject: ::core::option::Option<ReferenceSummary>,
    #[prost(string, tag = "2")]
    pub predicate: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub confidence: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub scope: ::core::option::Option<Scope>,
    #[prost(string, repeated, tag = "5")]
    pub native_versions: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub assessment_rule: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub parser_id: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub parser_version: ::prost::alloc::string::String,
    #[prost(string, tag = "9")]
    pub policy_version: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SelectedReplica {
    #[prost(message, optional, tag = "1")]
    pub selected: ::core::option::Option<ReferenceSummary>,
    #[prost(string, tag = "2")]
    pub selection_witness_sha256: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeRecovery {
    #[prost(string, tag = "1")]
    pub algorithm_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub algorithm_version: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub parameters_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub version_witness_sha256: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "5")]
    pub version_conditions: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SupportSemantics {
    #[prost(oneof = "support_semantics::Semantics", tags = "1, 2, 3")]
    pub semantics: ::core::option::Option<support_semantics::Semantics>,
}
/// Nested message and enum types in `SupportSemantics`.
pub mod support_semantics {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Semantics {
        #[prost(bool, tag = "1")]
        AllRequired(bool),
        #[prost(message, tag = "2")]
        SelectedReplica(super::SelectedReplica),
        #[prost(message, tag = "3")]
        NativeRecovery(super::NativeRecovery),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SupportGroup {
    #[prost(string, tag = "1")]
    pub group_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub scope: ::core::option::Option<Scope>,
    #[prost(message, optional, tag = "3")]
    pub semantics: ::core::option::Option<SupportSemantics>,
    #[prost(uint64, tag = "4")]
    pub member_count: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SupportMember {
    #[prost(string, tag = "1")]
    pub role: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub scope: ::core::option::Option<Scope>,
    #[prost(uint32, optional, tag = "3")]
    pub slot: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SupportSummary {
    #[prost(string, tag = "1")]
    pub link_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub assertion_version_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub relation: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub subject: ::core::option::Option<ReferenceSummary>,
    #[prost(message, optional, tag = "5")]
    pub input: ::core::option::Option<ReferenceSummary>,
    #[prost(bool, tag = "6")]
    pub required: bool,
    #[prost(message, optional, tag = "7")]
    pub group: ::core::option::Option<SupportGroup>,
    #[prost(message, optional, tag = "8")]
    pub member: ::core::option::Option<SupportMember>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExecutionSummary {
    #[prost(string, tag = "1")]
    pub link_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub subject: ::core::option::Option<ReferenceSummary>,
    #[prost(string, tag = "3")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub work_key: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub receipt_id: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub verification_kind: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "8")]
    pub scope: ::core::option::Option<Scope>,
    #[prost(message, optional, tag = "9")]
    pub coverage: ::core::option::Option<super::super::structure::coverage::v1::TargetCoverage>,
    #[prost(bool, optional, tag = "10")]
    pub coverage_complete: ::core::option::Option<bool>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NodeEntry {
    #[prost(string, tag = "1")]
    pub reference_json: ::prost::alloc::string::String,
    #[prost(uint32, tag = "2")]
    pub depth: u32,
    #[prost(string, tag = "3")]
    pub availability_json: ::prost::alloc::string::String,
    #[prost(bool, tag = "4")]
    pub linked: bool,
    #[prost(message, optional, tag = "5")]
    pub summary: ::core::option::Option<NodeSummary>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FactEntry {
    #[prost(string, tag = "1")]
    pub identity_json: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub content_sha256: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub definition_json: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub relation: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub ledger_sequence: u64,
    #[prost(message, optional, tag = "6")]
    pub summary: ::core::option::Option<FactSummary>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SupportEntry {
    #[prost(string, tag = "1")]
    pub link_json: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub summary: ::core::option::Option<SupportSummary>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExecutionEntry {
    #[prost(string, tag = "1")]
    pub link_json: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub summary: ::core::option::Option<ExecutionSummary>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Entry {
    #[prost(oneof = "entry::Entry", tags = "1, 2, 3, 4")]
    pub entry: ::core::option::Option<entry::Entry>,
}
/// Nested message and enum types in `Entry`.
pub mod entry {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Entry {
        #[prost(message, tag = "1")]
        Node(super::NodeEntry),
        #[prost(message, tag = "2")]
        Fact(super::FactEntry),
        #[prost(message, tag = "3")]
        Support(super::SupportEntry),
        #[prost(message, tag = "4")]
        Execution(super::ExecutionEntry),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LineagePage {
    #[prost(message, optional, tag = "1")]
    pub subject: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
    #[prost(string, tag = "2")]
    pub manifest_sha256: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub high_water: u64,
    #[prost(message, repeated, tag = "4")]
    pub entries: ::prost::alloc::vec::Vec<Entry>,
    #[prost(uint64, tag = "5")]
    pub nodes_visited: u64,
    #[prost(uint64, tag = "6")]
    pub edges_visited: u64,
    #[prost(string, repeated, tag = "7")]
    pub stop_reasons: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReadLineageResponse {
    #[prost(oneof = "read_lineage_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<read_lineage_response::Result>,
}
/// Nested message and enum types in `ReadLineageResponse`.
pub mod read_lineage_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LineagePage),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum Direction {
    Unspecified = 0,
    Forward = 1,
    Reverse = 2,
}
impl Direction {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            Direction::Unspecified => "DIRECTION_UNSPECIFIED",
            Direction::Forward => "DIRECTION_FORWARD",
            Direction::Reverse => "DIRECTION_REVERSE",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "DIRECTION_UNSPECIFIED" => Some(Self::Unspecified),
            "DIRECTION_FORWARD" => Some(Self::Forward),
            "DIRECTION_REVERSE" => Some(Self::Reverse),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
