use domain::{EdgeType, GraphEdge, GraphNode, NodeType};
use persistence_sqlite::repositories::graph_repo::GraphRepo;
use rusqlite::Connection;
use transport::dto::{
    GraphEdgeDto, GraphEdgeTypeDto, GraphNodeDto, GraphNodeTypeDto, GraphProvenanceEntryDto,
};

use super::GraphServiceError;

pub fn provenance_chain(
    conn: &Connection,
    edge_id: &str,
) -> Result<Vec<GraphProvenanceEntryDto>, GraphServiceError> {
    let edge = GraphRepo::new(conn)
        .find_edge_by_id(edge_id)
        .map_err(|error| GraphServiceError::Other(format!("edge query: {error}")))?
        .ok_or_else(|| GraphServiceError::NotFound(format!("edge not found: {edge_id}")))?;
    provenance_entries(&edge)
}
fn provenance_entries(edge: &GraphEdge) -> Result<Vec<GraphProvenanceEntryDto>, GraphServiceError> {
    let provenance = edge
        .provenance
        .as_deref()
        .map(domain::graph::GraphProvenance::decode)
        .transpose()?
        .unwrap_or_default();
    Ok(vec![GraphProvenanceEntryDto {
        edge_id: edge.id.clone(),
        source_rule_id: provenance.source_rule_id,
        source_parser: provenance.source_parser,
        extraction_timestamp: provenance.extraction_timestamp,
        parser_version: provenance.parser_version,
    }])
}

pub(super) fn node_to_dto(node: GraphNode) -> GraphNodeDto {
    GraphNodeDto {
        id: node.id,
        case_id: node.case_id,
        node_type: node_type_to_dto(&node.node_type),
        label: node.label,
        summary: node.summary,
        tags: node.tags,
        created_at: node.created_at,
    }
}

pub(super) fn edge_to_dto(edge: GraphEdge) -> GraphEdgeDto {
    GraphEdgeDto {
        id: edge.id,
        case_id: edge.case_id,
        source_id: edge.source_id,
        target_id: edge.target_id,
        edge_type: edge_type_to_dto(&edge.edge_type),
        confidence: edge.confidence,
        provenance: edge.provenance,
        created_at: edge.created_at,
    }
}

fn node_type_to_dto(node_type: &NodeType) -> GraphNodeTypeDto {
    match node_type {
        NodeType::File => GraphNodeTypeDto::File,
        NodeType::Artifact => GraphNodeTypeDto::Artifact,
        NodeType::TimelineEvent => GraphNodeTypeDto::TimelineEvent,
        NodeType::Entity => GraphNodeTypeDto::Entity,
        NodeType::Lead => GraphNodeTypeDto::Lead,
        NodeType::NotebookEntry => GraphNodeTypeDto::NotebookEntry,
    }
}

fn edge_type_to_dto(edge_type: &EdgeType) -> GraphEdgeTypeDto {
    match edge_type {
        EdgeType::Contains => GraphEdgeTypeDto::Contains,
        EdgeType::References => GraphEdgeTypeDto::References,
        EdgeType::CorrelatesWith => GraphEdgeTypeDto::CorrelatesWith,
        EdgeType::DerivesFrom => GraphEdgeTypeDto::DerivesFrom,
        EdgeType::Precedes => GraphEdgeTypeDto::Precedes,
        EdgeType::Cites => GraphEdgeTypeDto::Cites,
        EdgeType::Annotates => GraphEdgeTypeDto::Annotates,
    }
}
