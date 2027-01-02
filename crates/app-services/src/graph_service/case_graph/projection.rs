use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use chrono::Utc;
use domain::graph::{GraphProvenance, GraphProvenanceKind};
use domain::{EdgeType, GraphEdge, GraphNode, NodeType};
use persistence_source::repositories::GraphRepo;
use persistence_source::SourceReadSession;
use persistence_sqlite::repositories::CaseGraphProjection;
use persistence_sqlite::repositories::CaseGraphRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseReadSession;
use persistence_sqlite::CaseWriteSession;

use crate::entity_resolution::EntityMergeEngine;

use super::{
    manifest::{collect_case_graph_manifest, CaseGraphManifest},
    CASE_GRAPH_PROJECTION_VERSION,
};
use crate::case_projection_service::publication::{visibility, ProjectionWriter, Visibility};
use crate::graph_service::GraphServiceError;

const CASE_GRAPH_DB_RELATIVE_PATH: &str = "indexes/case-graph.db";
const MAX_ENTITY_NODES: usize = 250_000;
const MAX_DEFAULT_SEEDS: usize = 12;

pub(crate) struct CaseGraphHandle {
    pub connection: CaseReadSession,
    pub projection: CaseGraphProjection,
    publication: Visibility,
}

impl CaseGraphHandle {
    pub(crate) fn validate_publication(
        &self,
        case_conn: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        case_id: &str,
    ) -> Result<(), GraphServiceError> {
        self.publication
            .require_same(visibility(case_conn, case_root, case_id)?)?;
        Ok(())
    }
}
struct EntityMember {
    data_source_id: String,
    node: GraphNode,
}

struct ProjectedOverlay {
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    seed_ids: Vec<String>,
    hub_count: u64,
    totals: crate::case_projection_service::cache::CachedSourceGraphTotals,
}

pub(crate) fn build_case_graph(
    case_conn: &(impl CaseReadAccess + ?Sized),
    writer: &ProjectionWriter<'_>,
    case_id: &str,
) -> Result<(), GraphServiceError> {
    let case_root = writer.root();
    let path = case_graph_path(case_root);
    for _ in 0..2 {
        let manifest = collect_case_graph_manifest(case_conn, case_root, case_id)?;
        let mut graph_writer = CaseWriteSession::open_or_create_case_graph(&path)?;
        if current_projection(&graph_writer, case_id, &manifest.digest)?.is_some()
            && crate::case_projection_service::cache::read_case_graph_snapshot_cache(
                case_root,
                case_id,
                CASE_GRAPH_PROJECTION_VERSION,
                &manifest.digest,
            )
            .is_some()
        {
            return Ok(());
        }

        let overlay = build_overlay(case_id, &manifest)?;
        let verified = collect_case_graph_manifest(case_conn, case_root, case_id)?;
        if verified.digest != manifest.digest {
            continue;
        }
        let projection = CaseGraphProjection {
            case_id: case_id.to_string(),
            projection_version: CASE_GRAPH_PROJECTION_VERSION.to_string(),
            source_manifest: manifest.digest,
            built_at: Utc::now().to_rfc3339(),
            source_count: manifest.sources.len() as u32,
            cross_source_entity_count: overlay.hub_count,
            cross_source_edge_count: overlay.edges.len() as u64,
            seed_ids: overlay.seed_ids,
        };
        graph_writer.with_immediate_tx(|transaction| {
            CaseGraphRepo::new(transaction).replace_projection(
                &projection,
                &overlay.nodes,
                &overlay.edges,
            )
        })?;
        if let Err(error) = crate::case_projection_service::cache::write_case_graph_snapshot_cache(
            writer,
            case_id,
            CASE_GRAPH_PROJECTION_VERSION,
            &projection.source_manifest,
            &overlay.totals,
        ) {
            tracing::warn!(case_id, %error, "failed to persist case graph snapshot cache");
        }
        return Ok(());
    }
    Err(GraphServiceError::Other(
        "source graph changed repeatedly while building the case graph; retry after analysis completes"
            .to_string(),
    ))
}

/// Open the current case graph generation without creating or replacing it.
pub(crate) fn open_case_graph_if_current(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<Option<CaseGraphHandle>, GraphServiceError> {
    let publication = visibility(case_conn, case_root, case_id)?;
    if !matches!(publication, Visibility::Published(_)) {
        return Ok(None);
    }
    let path = case_graph_path(case_root);
    if !path.is_file() {
        return Ok(None);
    }
    let manifest = collect_case_graph_manifest(case_conn, case_root, case_id)?;
    let connection = CaseReadSession::open_case_graph(&path)?;
    let Some(projection) = current_projection(&connection, case_id, &manifest.digest)? else {
        return Ok(None);
    };
    Ok(Some(CaseGraphHandle {
        connection,
        projection,
        publication,
    }))
}

fn case_graph_path(case_root: &Path) -> PathBuf {
    case_root.join(CASE_GRAPH_DB_RELATIVE_PATH)
}

pub(crate) fn case_graph_exists(case_root: &Path) -> bool {
    case_graph_path(case_root).is_file()
}

fn current_projection(
    connection: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    source_manifest: &str,
) -> Result<Option<CaseGraphProjection>, GraphServiceError> {
    Ok(CaseGraphRepo::new(connection)
        .get_projection()?
        .filter(|projection| {
            projection.case_id == case_id
                && projection.projection_version == CASE_GRAPH_PROJECTION_VERSION
                && projection.source_manifest == source_manifest
        }))
}

fn build_overlay(
    case_id: &str,
    manifest: &CaseGraphManifest,
) -> Result<ProjectedOverlay, GraphServiceError> {
    let mut groups = BTreeMap::<(String, String), Vec<EntityMember>>::new();
    let mut entity_count = 0usize;
    let mut totals = crate::case_projection_service::cache::CachedSourceGraphTotals {
        total_nodes: 0,
        total_edges: 0,
        node_count_by_type: std::collections::HashMap::new(),
        edge_count_by_type: std::collections::HashMap::new(),
    };
    for source in &manifest.sources {
        let connection = SourceReadSession::open_at_path(&source.database_path)?;
        let snapshot = super::super::snapshot::get_graph_snapshot(&connection, case_id)?;
        totals.total_nodes = totals.total_nodes.saturating_add(snapshot.total_nodes);
        totals.total_edges = totals.total_edges.saturating_add(snapshot.total_edges);
        for (kind, count) in snapshot.node_count_by_type {
            *totals.node_count_by_type.entry(kind).or_default() += count;
        }
        for (kind, count) in snapshot.edge_count_by_type {
            *totals.edge_count_by_type.entry(kind).or_default() += count;
        }
        let remaining = MAX_ENTITY_NODES.saturating_sub(entity_count);
        let nodes = GraphRepo::new(&connection).list_nodes_by_type_for_case_bounded(
            case_id,
            &NodeType::Entity,
            remaining.saturating_add(1) as u32,
        )?;
        if nodes.len() > remaining {
            return Err(entity_limit_error());
        }
        entity_count = entity_count.saturating_add(nodes.len());
        collect_entity_groups(&mut groups, &source.data_source_id, nodes);
    }
    let mut overlay = project_groups(case_id, groups)?;
    overlay.totals = totals;
    Ok(overlay)
}

fn entity_limit_error() -> GraphServiceError {
    GraphServiceError::Unsupported(format!(
        "case graph entity projection exceeds the supported limit of {MAX_ENTITY_NODES} nodes"
    ))
}

fn collect_entity_groups(
    groups: &mut BTreeMap<(String, String), Vec<EntityMember>>,
    data_source_id: &domain::DataSourceId,
    nodes: Vec<GraphNode>,
) {
    for node in nodes {
        let entity_type = EntityMergeEngine::entity_type_from_tags(&node.tags);
        if matches!(entity_type.as_str(), "unknown" | "entity") {
            continue;
        }
        let canonical = EntityMergeEngine::canonicalize_entity(&node.label, &entity_type);
        if canonical.is_empty() {
            continue;
        }
        groups
            .entry((entity_type, canonical))
            .or_default()
            .push(EntityMember {
                data_source_id: data_source_id.0.clone(),
                node,
            });
    }
}

fn project_groups(
    case_id: &str,
    groups: BTreeMap<(String, String), Vec<EntityMember>>,
) -> Result<ProjectedOverlay, GraphServiceError> {
    let built_at = Utc::now().to_rfc3339();
    let mut mirrored = BTreeMap::<String, GraphNode>::new();
    let mut hubs = Vec::<(usize, usize, GraphNode)>::new();
    let mut edges = Vec::new();
    for ((entity_type, canonical), mut members) in groups {
        members.sort_by(|left, right| {
            left.data_source_id
                .cmp(&right.data_source_id)
                .then_with(|| left.node.id.cmp(&right.node.id))
        });
        let source_ids = members
            .iter()
            .map(|member| member.data_source_id.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if source_ids.len() < 2 {
            continue;
        }
        let member_count = members.len();
        let hub_id = case_entity_id(&entity_type, &canonical);
        let label = members
            .first()
            .map(|member| member.node.label.clone())
            .unwrap_or_else(|| canonical.clone());
        let hub = GraphNode {
            id: hub_id.clone(),
            case_id: case_id.to_string(),
            node_type: NodeType::Entity,
            label,
            summary: format!(
                "Exact {entity_type} identity shared by {} data sources",
                source_ids.len()
            ),
            tags: vec![
                "entity".to_string(),
                entity_type.clone(),
                "case-entity".to_string(),
                "cross-source".to_string(),
            ],
            created_at: built_at.clone(),
        };
        for member in members {
            let source_id = domain::DataSourceId(member.data_source_id.clone());
            let scoped = scope_node(member.node, &source_id);
            let edge_id = case_edge_id(&hub_id, &scoped.id);
            let provenance = entity_provenance(
                &entity_type,
                &canonical,
                &member.data_source_id,
                &source_ids,
            )?;
            edges.push(GraphEdge {
                id: edge_id,
                case_id: case_id.to_string(),
                source_id: scoped.id.clone(),
                target_id: hub_id.clone(),
                edge_type: EdgeType::CorrelatesWith,
                confidence: Some(1.0),
                provenance: Some(provenance),
                created_at: built_at.clone(),
            });
            mirrored.insert(scoped.id.clone(), scoped);
        }
        hubs.push((source_ids.len(), member_count, hub));
    }
    hubs.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| right.1.cmp(&left.1))
            .then_with(|| left.2.id.cmp(&right.2.id))
    });
    let seed_ids = hubs
        .iter()
        .take(MAX_DEFAULT_SEEDS)
        .map(|(_, _, node)| node.id.clone())
        .collect();
    let hub_count = hubs.len() as u64;
    let mut nodes = mirrored.into_values().collect::<Vec<_>>();
    nodes.extend(hubs.into_iter().map(|(_, _, node)| node));
    nodes.sort_by(|left, right| left.id.cmp(&right.id));
    edges.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(ProjectedOverlay {
        nodes,
        edges,
        seed_ids,
        hub_count,
        totals: crate::case_projection_service::cache::CachedSourceGraphTotals {
            total_nodes: 0,
            total_edges: 0,
            node_count_by_type: std::collections::HashMap::new(),
            edge_count_by_type: std::collections::HashMap::new(),
        },
    })
}

fn entity_provenance(
    entity_type: &str,
    canonical: &str,
    source_id: &str,
    source_ids: &[String],
) -> Result<String, GraphServiceError> {
    Ok(GraphProvenance {
        lead_id: Some("case-cross-source-entity-exact-v1".into()),
        families: vec!["entity_resolution".into()],
        match_signals: Some(vec![
            "exact canonical entity identity across data sources".into()
        ]),
        canonical_hash: Some(identity_hash(entity_type, canonical)),
        entity_type: Some(entity_type.into()),
        data_source_id: Some(source_id.into()),
        peer_data_source_ids: source_ids.to_vec(),
        projection_version: Some(CASE_GRAPH_PROJECTION_VERSION.into()),
        ..GraphProvenance::new(GraphProvenanceKind::CaseCrossSourceEntity)
    }
    .encode()?)
}

fn case_entity_id(entity_type: &str, canonical: &str) -> String {
    format!("case:entity:{}", identity_hash(entity_type, canonical))
}

fn case_edge_id(hub_id: &str, source_id: &str) -> String {
    let digest = blake3::hash(format!("{hub_id}\0{source_id}").as_bytes());
    format!("case:edge:correlates:{digest}")
}

fn identity_hash(entity_type: &str, canonical: &str) -> String {
    blake3::hash(format!("{entity_type}\0{canonical}").as_bytes())
        .to_hex()
        .to_string()
}

fn scope_node(mut node: GraphNode, source_id: &domain::DataSourceId) -> GraphNode {
    node.id = persistence_source::control::encode_source_scoped_id(source_id, &node.id);
    node
}
