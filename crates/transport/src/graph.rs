use crate::{
    proto::meow::graph::v1 as wire,
    CommandError,
};
use domain::{graph as graph_model, graph_query as model};
use prost::Message;

fn node_type(value: graph_model::NodeType) -> wire::GraphNodeType {
    match value {
        graph_model::NodeType::File => wire::GraphNodeType::File,
        graph_model::NodeType::Artifact => wire::GraphNodeType::Artifact,
        graph_model::NodeType::TimelineEvent => wire::GraphNodeType::TimelineEvent,
        graph_model::NodeType::Entity => wire::GraphNodeType::Entity,
        graph_model::NodeType::Lead => wire::GraphNodeType::Lead,
        graph_model::NodeType::NotebookEntry => wire::GraphNodeType::NotebookEntry,
    }
}

fn edge_type(value: graph_model::EdgeType) -> wire::GraphEdgeType {
    match value {
        graph_model::EdgeType::Contains => wire::GraphEdgeType::Contains,
        graph_model::EdgeType::References => wire::GraphEdgeType::References,
        graph_model::EdgeType::CorrelatesWith => wire::GraphEdgeType::CorrelatesWith,
        graph_model::EdgeType::DerivesFrom => wire::GraphEdgeType::DerivesFrom,
        graph_model::EdgeType::Precedes => wire::GraphEdgeType::Precedes,
        graph_model::EdgeType::Cites => wire::GraphEdgeType::Cites,
        graph_model::EdgeType::Annotates => wire::GraphEdgeType::Annotates,
    }
}

pub fn node(value: graph_model::GraphNode) -> wire::GraphNode {
    wire::GraphNode {
        id: value.id,
        case_id: value.case_id,
        node_type: node_type(value.node_type) as i32,
        label: value.label,
        summary: value.summary,
        tags: value.tags,
        created_at: value.created_at,
    }
}

pub fn edge(value: graph_model::GraphEdge) -> wire::GraphEdge {
    wire::GraphEdge {
        id: value.id,
        case_id: value.case_id,
        source_id: value.source_id,
        target_id: value.target_id,
        edge_type: edge_type(value.edge_type) as i32,
        confidence: value.confidence,
        provenance: value.provenance,
        created_at: value.created_at,
    }
}

pub fn query(value: wire::GraphQuery) -> model::GraphQuery {
    model::GraphQuery {
        start_ids: value.start_ids,
        edge_types: value.edge_types,
        max_depth: value.max_depth,
        confidence_floor: value.confidence_floor,
        limit: value.limit,
        edge_limit: value.edge_limit,
    }
}

fn query_result(value: model::GraphQueryResult) -> wire::GraphQueryResult {
    wire::GraphQueryResult {
        nodes: value.nodes.into_iter().map(node).collect(),
        edges: value.edges.into_iter().map(edge).collect(),
        node_count: value.node_count,
        edge_count: value.edge_count,
        truncated: value.truncated,
        max_depth_reached: value.max_depth_reached,
        data_source_ids: value.data_source_ids,
        projection_status: value.projection_status,
    }
}

fn snapshot(value: model::GraphSnapshot) -> wire::GraphSnapshot {
    wire::GraphSnapshot {
        node_count_by_type: value.node_count_by_type.into_iter().collect(),
        edge_count_by_type: value.edge_count_by_type.into_iter().collect(),
        total_nodes: value.total_nodes,
        total_edges: value.total_edges,
        density: value.density,
        largest_component_size: value.largest_component_size,
        data_source_count: value.data_source_count,
        cross_source_entity_count: value.cross_source_entity_count,
        cross_source_edge_count: value.cross_source_edge_count,
        seed_ids: value.seed_ids,
        projection_built_at: value.projection_built_at,
        projection_status: value.projection_status,
    }
}

fn provenance(value: model::GraphProvenanceEntry) -> wire::GraphProvenanceEntry {
    wire::GraphProvenanceEntry {
        edge_id: value.edge_id,
        source_rule_id: value.source_rule_id,
        source_parser: value.source_parser,
        extraction_timestamp: value.extraction_timestamp,
        parser_version: value.parser_version,
    }
}

pub fn snapshot_response(
    result: Result<model::GraphSnapshot, CommandError>,
) -> Vec<u8> {
    use wire::get_graph_snapshot_response::Result;
    wire::GetGraphSnapshotResponse {
        result: Some(match result {
            Ok(value) => Result::Value(snapshot(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn query_response(
    result: Result<model::GraphQueryResult, CommandError>,
) -> Vec<u8> {
    use wire::query_graph_response::Result;
    wire::QueryGraphResponse {
        result: Some(match result {
            Ok(value) => Result::Value(query_result(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn nodes_response(
    result: Result<Vec<graph_model::GraphNode>, CommandError>,
) -> Vec<u8> {
    use wire::list_graph_nodes_response::Result;
    wire::ListGraphNodesResponse {
        result: Some(match result {
            Ok(values) => Result::Value(wire::GraphNodes {
                nodes: values.into_iter().map(node).collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn neighborhood_response(
    result: Result<model::GraphQueryResult, CommandError>,
) -> Vec<u8> {
    use wire::get_node_neighborhood_response::Result;
    wire::GetNodeNeighborhoodResponse {
        result: Some(match result {
            Ok(value) => Result::Value(query_result(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn provenance_response(
    result: Result<Vec<model::GraphProvenanceEntry>, CommandError>,
) -> Vec<u8> {
    use wire::get_provenance_chain_response::Result;
    wire::GetProvenanceChainResponse {
        result: Some(match result {
            Ok(values) => Result::Value(wire::GraphProvenanceEntries {
                entries: values.into_iter().map(provenance).collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
