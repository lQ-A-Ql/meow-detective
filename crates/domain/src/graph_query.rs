use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::graph::{GraphEdge, GraphNode};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphQuery {
    pub start_ids: Vec<String>,
    pub edge_types: Vec<String>,
    pub max_depth: u32,
    pub confidence_floor: Option<f64>,
    pub limit: u32,
    pub edge_limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphQueryResult {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub node_count: u32,
    pub edge_count: u32,
    pub truncated: bool,
    pub max_depth_reached: u32,
    pub data_source_ids: Vec<String>,
    pub projection_status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListGraphNodesRequest {
    pub limit: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphSnapshot {
    pub node_count_by_type: HashMap<String, u64>,
    pub edge_count_by_type: HashMap<String, u64>,
    pub total_nodes: u64,
    pub total_edges: u64,
    pub density: f64,
    pub largest_component_size: u64,
    pub data_source_count: u32,
    pub cross_source_entity_count: u64,
    pub cross_source_edge_count: u64,
    pub seed_ids: Vec<String>,
    pub projection_built_at: Option<String>,
    pub projection_status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetNodeNeighborhoodRequest {
    pub node_id: String,
    pub depth: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetProvenanceChainRequest {
    pub edge_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphProvenanceEntry {
    pub edge_id: String,
    pub source_rule_id: Option<String>,
    pub source_parser: Option<String>,
    pub extraction_timestamp: Option<String>,
    pub parser_version: Option<String>,
}
