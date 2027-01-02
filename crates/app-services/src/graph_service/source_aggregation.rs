use std::{collections::HashMap, path::Path, sync::atomic::AtomicBool};

use domain::graph_query::{GraphProvenanceEntry, GraphQuery, GraphQueryResult, GraphSnapshot};
use domain::{CaseId, DataSourceId, GraphNode};
use persistence_sqlite::CaseReadAccess;

use persistence_source::control::encode_source_scoped_id;
use source_kernel::source_db;

use super::{
    case_graph::build_case_graph,
    query::{case_provenance_chain, provenance_chain},
    snapshot::{get_graph_snapshot, graph_density},
    GraphServiceError,
};

pub(crate) fn rebuild_case_graph_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    writer: &crate::case_projection_service::publication::ProjectionWriter<'_>,
    case_id: &str,
    cancel_token: &AtomicBool,
) -> Result<(), GraphServiceError> {
    ensure_not_cancelled(cancel_token)?;
    build_case_graph(case_conn, writer, case_id)?;
    ensure_not_cancelled(cancel_token)
}

fn ensure_not_cancelled(cancel_token: &AtomicBool) -> Result<(), GraphServiceError> {
    if cancel_token.load(std::sync::atomic::Ordering::Relaxed) {
        Err(GraphServiceError::Cancelled)
    } else {
        Ok(())
    }
}

pub fn get_graph_snapshot_for_case_read_only(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<GraphSnapshot, GraphServiceError> {
    let case = CaseId(case_id.to_string());
    source_db::ready_data_sources(case_conn, &case)?;
    let overlay = super::case_graph::open_case_graph_if_current(case_conn, case_root, case_id)?;
    let mut merged = empty_snapshot();
    let cached_totals = overlay.as_ref().and_then(|case_graph| {
        crate::case_projection_service::cache::read_case_graph_snapshot_cache(
            case_root,
            case_id,
            super::case_graph::CASE_GRAPH_PROJECTION_VERSION,
            &case_graph.projection.source_manifest,
        )
    });
    if let Some(totals) = cached_totals {
        merged.total_nodes = totals.total_nodes;
        merged.total_edges = totals.total_edges;
        merged.node_count_by_type = totals.node_count_by_type;
        merged.edge_count_by_type = totals.edge_count_by_type;
    } else {
        let sources = source_db::ready_source_reads(case_conn, case_root, &case)?;
        for item in sources {
            let (_, source_conn) = item?;
            merge_snapshot(&mut merged, get_graph_snapshot(&source_conn, case_id)?);
        }
    }
    let mut projection_status = if super::case_graph::case_graph_exists(case_root) {
        "stale"
    } else {
        "missing"
    };
    if let Some(case_graph) = overlay {
        case_graph.validate_publication(case_conn, case_root, case_id)?;
        let projection = case_graph.projection;
        merged.total_nodes = merged
            .total_nodes
            .saturating_add(projection.cross_source_entity_count);
        merged.total_edges = merged
            .total_edges
            .saturating_add(projection.cross_source_edge_count);
        *merged
            .node_count_by_type
            .entry("entity".into())
            .or_default() += projection.cross_source_entity_count;
        *merged
            .edge_count_by_type
            .entry("correlates_with".into())
            .or_default() += projection.cross_source_edge_count;
        merged.data_source_count = projection.source_count;
        merged.cross_source_entity_count = projection.cross_source_entity_count;
        merged.cross_source_edge_count = projection.cross_source_edge_count;
        merged.seed_ids = projection.seed_ids;
        merged.projection_built_at = Some(projection.built_at);
        projection_status = "ready";
    }
    merged.density = graph_density(merged.total_nodes, merged.total_edges);
    merged.projection_status = projection_status.to_string();
    Ok(merged)
}

pub fn query_graph_for_case_read_only(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
    query: GraphQuery,
) -> Result<GraphQueryResult, GraphServiceError> {
    super::case_graph::query_case_graph_read_only(case_conn, case_root, case_id, query)
}

pub fn get_node_neighborhood_for_case_read_only(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
    node_id: &str,
    depth: u32,
) -> Result<GraphQueryResult, GraphServiceError> {
    super::case_graph::query_case_graph_read_only(
        case_conn,
        case_root,
        case_id,
        GraphQuery {
            start_ids: vec![node_id.to_string()],
            edge_types: Vec::new(),
            max_depth: depth,
            confidence_floor: None,
            limit: 200,
            edge_limit: 600,
        },
    )
}

pub fn get_provenance_chain_for_case_read_only(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
    edge_id: &str,
) -> Result<Vec<GraphProvenanceEntry>, GraphServiceError> {
    if edge_id.starts_with("case:edge:") {
        let Some(case_graph) =
            super::case_graph::open_case_graph_if_current(case_conn, case_root, case_id)?
        else {
            return Err(GraphServiceError::NotFound(
                "case graph projection is not current".into(),
            ));
        };
        let result = case_provenance_chain(&case_graph.connection, edge_id)?;
        case_graph.validate_publication(case_conn, case_root, case_id)?;
        return Ok(result);
    }
    let (source_id, local_id) = parse_scoped_id("Graph edge id", edge_id, "graph edges")?;
    let source = source_db::open_ready_source_read_only_by_id(
        case_conn,
        case_root,
        &CaseId(case_id.to_string()),
        &source_id,
    )?;
    let mut entries = provenance_chain(&source.connection, &local_id)?;
    for entry in &mut entries {
        entry.edge_id = encode_source_scoped_id(&source_id, &entry.edge_id);
    }
    Ok(entries)
}

pub(crate) fn scope_graph_node(mut node: GraphNode, data_source_id: &DataSourceId) -> GraphNode {
    node.id = encode_source_scoped_id(data_source_id, &node.id);
    node
}

fn parse_scoped_id(
    label: &str,
    value: &str,
    subject: &str,
) -> Result<(DataSourceId, String), GraphServiceError> {
    persistence_source::control::parse_source_scoped_id(label, value).map_err(|error| {
        GraphServiceError::InvalidInput(format!(
            "{error}; source database {subject} require ds:<dataSourceId>:<localId>"
        ))
    })
}

fn merge_snapshot(target: &mut GraphSnapshot, source: GraphSnapshot) {
    merge_counts(&mut target.node_count_by_type, source.node_count_by_type);
    merge_counts(&mut target.edge_count_by_type, source.edge_count_by_type);
    target.total_nodes = target.total_nodes.saturating_add(source.total_nodes);
    target.total_edges = target.total_edges.saturating_add(source.total_edges);
}

fn merge_counts(target: &mut HashMap<String, u64>, source: HashMap<String, u64>) {
    for (key, count) in source {
        *target.entry(key).or_default() += count;
    }
}

fn empty_snapshot() -> GraphSnapshot {
    GraphSnapshot {
        node_count_by_type: HashMap::new(),
        edge_count_by_type: HashMap::new(),
        total_nodes: 0,
        total_edges: 0,
        density: 0.0,
        largest_component_size: 0,
        data_source_count: 0,
        cross_source_entity_count: 0,
        cross_source_edge_count: 0,
        seed_ids: Vec::new(),
        projection_built_at: None,
        projection_status: "missing".to_string(),
    }
}
