// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GraphNode {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(enumeration = "GraphNodeType", tag = "3")]
    pub node_type: i32,
    #[prost(string, tag = "4")]
    pub label: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub summary: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "6")]
    pub tags: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "7")]
    pub created_at: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GraphEdge {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub target_id: ::prost::alloc::string::String,
    #[prost(enumeration = "GraphEdgeType", tag = "5")]
    pub edge_type: i32,
    #[prost(double, optional, tag = "6")]
    pub confidence: ::core::option::Option<f64>,
    #[prost(string, optional, tag = "7")]
    pub provenance: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "8")]
    pub created_at: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GraphQuery {
    #[prost(string, repeated, tag = "1")]
    pub start_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "2")]
    pub edge_types: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(uint32, tag = "3")]
    pub max_depth: u32,
    #[prost(double, optional, tag = "4")]
    pub confidence_floor: ::core::option::Option<f64>,
    #[prost(uint32, tag = "5")]
    pub limit: u32,
    #[prost(uint32, tag = "6")]
    pub edge_limit: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GraphQueryResult {
    #[prost(message, repeated, tag = "1")]
    pub nodes: ::prost::alloc::vec::Vec<GraphNode>,
    #[prost(message, repeated, tag = "2")]
    pub edges: ::prost::alloc::vec::Vec<GraphEdge>,
    #[prost(uint32, tag = "3")]
    pub node_count: u32,
    #[prost(uint32, tag = "4")]
    pub edge_count: u32,
    #[prost(bool, tag = "5")]
    pub truncated: bool,
    #[prost(uint32, tag = "6")]
    pub max_depth_reached: u32,
    #[prost(string, repeated, tag = "7")]
    pub data_source_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "8")]
    pub projection_status: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GraphSnapshot {
    #[prost(map = "string, uint64", tag = "1")]
    pub node_count_by_type: ::std::collections::HashMap<::prost::alloc::string::String, u64>,
    #[prost(map = "string, uint64", tag = "2")]
    pub edge_count_by_type: ::std::collections::HashMap<::prost::alloc::string::String, u64>,
    #[prost(uint64, tag = "3")]
    pub total_nodes: u64,
    #[prost(uint64, tag = "4")]
    pub total_edges: u64,
    #[prost(double, tag = "5")]
    pub density: f64,
    #[prost(uint64, tag = "6")]
    pub largest_component_size: u64,
    #[prost(uint32, tag = "7")]
    pub data_source_count: u32,
    #[prost(uint64, tag = "8")]
    pub cross_source_entity_count: u64,
    #[prost(uint64, tag = "9")]
    pub cross_source_edge_count: u64,
    #[prost(string, repeated, tag = "10")]
    pub seed_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "11")]
    pub projection_built_at: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "12")]
    pub projection_status: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GraphProvenanceEntry {
    #[prost(string, tag = "1")]
    pub edge_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub source_rule_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub source_parser: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub extraction_timestamp: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub parser_version: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetGraphSnapshotRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct QueryGraphRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub query: ::core::option::Option<GraphQuery>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListGraphNodesRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "2")]
    pub limit: u32,
    #[prost(uint32, tag = "3")]
    pub offset: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetNodeNeighborhoodRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub node_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub depth: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetProvenanceChainRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub edge_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetGraphSnapshotResponse {
    #[prost(oneof = "get_graph_snapshot_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_graph_snapshot_response::Result>,
}
/// Nested message and enum types in `GetGraphSnapshotResponse`.
pub mod get_graph_snapshot_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::GraphSnapshot),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct QueryGraphResponse {
    #[prost(oneof = "query_graph_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<query_graph_response::Result>,
}
/// Nested message and enum types in `QueryGraphResponse`.
pub mod query_graph_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::GraphQueryResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListGraphNodesResponse {
    #[prost(oneof = "list_graph_nodes_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<list_graph_nodes_response::Result>,
}
/// Nested message and enum types in `ListGraphNodesResponse`.
pub mod list_graph_nodes_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::GraphNodes),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GraphNodes {
    #[prost(message, repeated, tag = "1")]
    pub nodes: ::prost::alloc::vec::Vec<GraphNode>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetNodeNeighborhoodResponse {
    #[prost(oneof = "get_node_neighborhood_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_node_neighborhood_response::Result>,
}
/// Nested message and enum types in `GetNodeNeighborhoodResponse`.
pub mod get_node_neighborhood_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::GraphQueryResult),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GetProvenanceChainResponse {
    #[prost(oneof = "get_provenance_chain_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<get_provenance_chain_response::Result>,
}
/// Nested message and enum types in `GetProvenanceChainResponse`.
pub mod get_provenance_chain_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::GraphProvenanceEntries),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GraphProvenanceEntries {
    #[prost(message, repeated, tag = "1")]
    pub entries: ::prost::alloc::vec::Vec<GraphProvenanceEntry>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum GraphNodeType {
    Unspecified = 0,
    File = 1,
    Artifact = 2,
    TimelineEvent = 3,
    Entity = 4,
    Lead = 5,
    NotebookEntry = 6,
}
impl GraphNodeType {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            GraphNodeType::Unspecified => "GRAPH_NODE_TYPE_UNSPECIFIED",
            GraphNodeType::File => "GRAPH_NODE_TYPE_FILE",
            GraphNodeType::Artifact => "GRAPH_NODE_TYPE_ARTIFACT",
            GraphNodeType::TimelineEvent => "GRAPH_NODE_TYPE_TIMELINE_EVENT",
            GraphNodeType::Entity => "GRAPH_NODE_TYPE_ENTITY",
            GraphNodeType::Lead => "GRAPH_NODE_TYPE_LEAD",
            GraphNodeType::NotebookEntry => "GRAPH_NODE_TYPE_NOTEBOOK_ENTRY",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "GRAPH_NODE_TYPE_UNSPECIFIED" => Some(Self::Unspecified),
            "GRAPH_NODE_TYPE_FILE" => Some(Self::File),
            "GRAPH_NODE_TYPE_ARTIFACT" => Some(Self::Artifact),
            "GRAPH_NODE_TYPE_TIMELINE_EVENT" => Some(Self::TimelineEvent),
            "GRAPH_NODE_TYPE_ENTITY" => Some(Self::Entity),
            "GRAPH_NODE_TYPE_LEAD" => Some(Self::Lead),
            "GRAPH_NODE_TYPE_NOTEBOOK_ENTRY" => Some(Self::NotebookEntry),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum GraphEdgeType {
    Unspecified = 0,
    Contains = 1,
    References = 2,
    CorrelatesWith = 3,
    DerivesFrom = 4,
    Precedes = 5,
    Cites = 6,
    Annotates = 7,
}
impl GraphEdgeType {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            GraphEdgeType::Unspecified => "GRAPH_EDGE_TYPE_UNSPECIFIED",
            GraphEdgeType::Contains => "GRAPH_EDGE_TYPE_CONTAINS",
            GraphEdgeType::References => "GRAPH_EDGE_TYPE_REFERENCES",
            GraphEdgeType::CorrelatesWith => "GRAPH_EDGE_TYPE_CORRELATES_WITH",
            GraphEdgeType::DerivesFrom => "GRAPH_EDGE_TYPE_DERIVES_FROM",
            GraphEdgeType::Precedes => "GRAPH_EDGE_TYPE_PRECEDES",
            GraphEdgeType::Cites => "GRAPH_EDGE_TYPE_CITES",
            GraphEdgeType::Annotates => "GRAPH_EDGE_TYPE_ANNOTATES",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "GRAPH_EDGE_TYPE_UNSPECIFIED" => Some(Self::Unspecified),
            "GRAPH_EDGE_TYPE_CONTAINS" => Some(Self::Contains),
            "GRAPH_EDGE_TYPE_REFERENCES" => Some(Self::References),
            "GRAPH_EDGE_TYPE_CORRELATES_WITH" => Some(Self::CorrelatesWith),
            "GRAPH_EDGE_TYPE_DERIVES_FROM" => Some(Self::DerivesFrom),
            "GRAPH_EDGE_TYPE_PRECEDES" => Some(Self::Precedes),
            "GRAPH_EDGE_TYPE_CITES" => Some(Self::Cites),
            "GRAPH_EDGE_TYPE_ANNOTATES" => Some(Self::Annotates),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
