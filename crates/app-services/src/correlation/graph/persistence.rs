use super::super::CorrelationError;
use chrono::Utc;
use domain::graph::{GraphProvenance, GraphProvenanceKind};
use domain::{EdgeType, GraphEdge};
use persistence_source::repositories::correlation_repo;
use persistence_sqlite::repositories::graph_repo::GraphRepo;
use rusqlite::Connection;
use transport::dto::{CorrelationConfidenceDto, CorrelationLeadDto};

pub(crate) fn persist_correlation_edges(
    conn: &Connection,
    leads: &[CorrelationLeadDto],
) -> Result<(), CorrelationError> {
    if leads.is_empty() {
        return Ok(());
    }
    let Some(case_id) = resolve_case_id(conn)? else {
        return Ok(());
    };
    let edges = build_edges(leads, &case_id, &Utc::now().to_rfc3339())?;
    if edges.is_empty() {
        return Ok(());
    }
    if let Err(error) = GraphRepo::new(conn).insert_edges_batch(&edges) {
        tracing::warn!("correlation graph edge insert (non-fatal): {error}");
    }
    Ok(())
}

fn resolve_case_id(conn: &Connection) -> Result<Option<String>, CorrelationError> {
    correlation_repo::resolve_case_id(conn).map_err(|error| {
        CorrelationError::Other(format!("resolve case_id for correlation edges: {error}"))
    })
}

fn build_edges(
    leads: &[CorrelationLeadDto],
    case_id: &str,
    created_at: &str,
) -> Result<Vec<GraphEdge>, CorrelationError> {
    let mut edges = Vec::new();
    for lead in leads {
        let confidence = map_correlation_confidence(&lead.confidence);
        for node_id in &lead.supporting_node_ids {
            if let Some(artifact_id) = node_id.strip_prefix("artifact:") {
                edges.push(GraphEdge {
                    id: format!("correlates_with:{artifact_id}:{}", lead.primary_file_id),
                    case_id: case_id.to_string(),
                    source_id: artifact_id.to_string(),
                    target_id: lead.primary_file_id.clone(),
                    edge_type: EdgeType::CorrelatesWith,
                    confidence: Some(confidence),
                    provenance: Some(build_correlation_provenance(lead, artifact_id)?),
                    created_at: created_at.to_string(),
                });
            }
        }
    }
    Ok(edges)
}

fn map_correlation_confidence(confidence: &CorrelationConfidenceDto) -> f64 {
    match confidence {
        CorrelationConfidenceDto::Direct => 1.0,
        CorrelationConfidenceDto::Strong => 0.9,
        CorrelationConfidenceDto::Weak => 0.5,
        CorrelationConfidenceDto::Heuristic => 0.3,
    }
}

fn build_correlation_provenance(
    lead: &CorrelationLeadDto,
    artifact_id: &str,
) -> Result<String, serde_json::Error> {
    let origin = lead
        .provenance
        .iter()
        .find(|origin| origin.source_kind == "artifact" && origin.source_record_id == artifact_id);
    GraphProvenance {
        lead_id: Some(lead.id.clone()),
        match_signals: Some(lead.match_signals.clone()),
        families: lead.families.clone(),
        source_parser: origin.and_then(|origin| origin.producer.clone()),
        parser_version: origin.and_then(|origin| origin.producer_version.clone()),
        ..GraphProvenance::new(GraphProvenanceKind::CorrelationRule)
    }
    .encode()
}
