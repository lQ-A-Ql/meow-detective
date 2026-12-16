use domain::{EdgeType, GraphEdge, GraphNode, NodeType};

pub(super) const NODE_COLUMNS: &str = "id, case_id, node_type, label, summary, tags, created_at";
pub(super) const EDGE_COLUMNS: &str =
    "id, case_id, source_id, target_id, edge_type, confidence, provenance, created_at";

pub(super) fn node_type_str(node_type: &NodeType) -> &'static str {
    match node_type {
        NodeType::File => "file",
        NodeType::Artifact => "artifact",
        NodeType::TimelineEvent => "timeline_event",
        NodeType::Entity => "entity",
        NodeType::Lead => "lead",
        NodeType::NotebookEntry => "notebook_entry",
    }
}

fn parse_node_type(value: &str, column: usize) -> rusqlite::Result<NodeType> {
    Ok(match value {
        "file" => NodeType::File,
        "artifact" => NodeType::Artifact,
        "timeline_event" => NodeType::TimelineEvent,
        "entity" => NodeType::Entity,
        "lead" => NodeType::Lead,
        "notebook_entry" => NodeType::NotebookEntry,
        _ => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                column,
                rusqlite::types::Type::Text,
                std::io::Error::new(std::io::ErrorKind::InvalidData, "unknown graph node type")
                    .into(),
            ))
        }
    })
}

pub(super) fn edge_type_str(edge_type: &EdgeType) -> &'static str {
    match edge_type {
        EdgeType::Contains => "contains",
        EdgeType::References => "references",
        EdgeType::CorrelatesWith => "correlates_with",
        EdgeType::DerivesFrom => "derives_from",
        EdgeType::Precedes => "precedes",
        EdgeType::Cites => "cites",
        EdgeType::Annotates => "annotates",
    }
}

pub(super) fn parse_edge_type(value: &str, column: usize) -> rusqlite::Result<EdgeType> {
    Ok(match value {
        "contains" => EdgeType::Contains,
        "references" => EdgeType::References,
        "correlates_with" => EdgeType::CorrelatesWith,
        "derives_from" => EdgeType::DerivesFrom,
        "precedes" => EdgeType::Precedes,
        "cites" => EdgeType::Cites,
        "annotates" => EdgeType::Annotates,
        _ => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                column,
                rusqlite::types::Type::Text,
                std::io::Error::new(std::io::ErrorKind::InvalidData, "unknown graph edge type")
                    .into(),
            ))
        }
    })
}

pub(super) fn row_to_node(row: &rusqlite::Row<'_>) -> rusqlite::Result<GraphNode> {
    let tags = parse_tags(&row.get::<_, String>(5)?, 5)?;
    Ok(GraphNode {
        id: row.get(0)?,
        case_id: row.get(1)?,
        node_type: parse_node_type(&row.get::<_, String>(2)?, 2)?,
        label: row.get(3)?,
        summary: row.get(4)?,
        tags,
        created_at: row.get(6)?,
    })
}

pub(super) fn row_to_edge(row: &rusqlite::Row<'_>) -> rusqlite::Result<GraphEdge> {
    Ok(GraphEdge {
        id: row.get(0)?,
        case_id: row.get(1)?,
        source_id: row.get(2)?,
        target_id: row.get(3)?,
        edge_type: parse_edge_type(&row.get::<_, String>(4)?, 4)?,
        confidence: row.get(5)?,
        provenance: row.get(6)?,
        created_at: row.get(7)?,
    })
}

pub(super) fn row_to_edge_node_pair(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<(GraphEdge, GraphNode)> {
    let edge = row_to_edge(row)?;
    let node = GraphNode {
        id: row.get(8)?,
        case_id: row.get(9)?,
        node_type: parse_node_type(&row.get::<_, String>(10)?, 10)?,
        label: row.get(11)?,
        summary: row.get(12)?,
        tags: parse_tags(&row.get::<_, String>(13)?, 13)?,
        created_at: row.get(14)?,
    };
    Ok((edge, node))
}

fn parse_tags(value: &str, column: usize) -> rusqlite::Result<Vec<String>> {
    serde_json::from_str(value).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}
