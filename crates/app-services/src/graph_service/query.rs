use domain::{graph_query::GraphProvenanceEntry, GraphEdge};
use persistence_source::{repositories::graph_repo::GraphRepo, SourceReadAccess};
use persistence_sqlite::CaseReadAccess;

use super::GraphServiceError;

pub fn provenance_chain(
    conn: &(impl SourceReadAccess + ?Sized),
    edge_id: &str,
) -> Result<Vec<GraphProvenanceEntry>, GraphServiceError> {
    let edge = GraphRepo::new(conn)
        .find_edge_by_id(edge_id)
        .map_err(|error| GraphServiceError::Other(format!("edge query: {error}")))?
        .ok_or_else(|| GraphServiceError::NotFound(format!("edge not found: {edge_id}")))?;
    provenance_entries(&edge)
}
pub(super) fn case_provenance_chain(
    connection: &(impl CaseReadAccess + ?Sized),
    edge_id: &str,
) -> Result<Vec<GraphProvenanceEntry>, GraphServiceError> {
    let edge = persistence_sqlite::repositories::graph_repo::GraphRepo::new(connection)
        .find_edge_by_id(edge_id)
        .map_err(|error| GraphServiceError::Other(format!("edge query: {error}")))?
        .ok_or_else(|| GraphServiceError::NotFound(format!("edge not found: {edge_id}")))?;
    provenance_entries(&edge)
}

fn provenance_entries(edge: &GraphEdge) -> Result<Vec<GraphProvenanceEntry>, GraphServiceError> {
    let provenance = edge
        .provenance
        .as_deref()
        .map(domain::graph::GraphProvenance::decode)
        .transpose()?
        .unwrap_or_default();
    Ok(vec![GraphProvenanceEntry {
        edge_id: edge.id.clone(),
        source_rule_id: provenance.source_rule_id,
        source_parser: provenance.source_parser,
        extraction_timestamp: provenance.extraction_timestamp,
        parser_version: provenance.parser_version,
    }])
}
