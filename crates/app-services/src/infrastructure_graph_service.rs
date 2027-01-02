use domain::infrastructure_graph::{
    InfrastructureGraph, InfrastructureGraphEdge, InfrastructureGraphNode,
    InfrastructureNetworkFact,
};
use domain::CaseId;
use persistence_sqlite::repositories::InfrastructureGraphRepo;
use persistence_sqlite::CaseReadAccess;
use std::sync::atomic::{AtomicBool, Ordering};

mod kubernetes_network_facts;
mod network_facts;
mod network_input;
mod network_projection;
mod network_relations;
mod platform_facts;
mod provenance;
mod storage_projection;
mod structure_facts;

#[derive(Debug, thiserror::Error)]
pub enum InfrastructureProjectionError {
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error("infrastructure projection cancelled")]
    Cancelled,
}

impl domain::error::ServiceErrorCategory for InfrastructureProjectionError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Db(_) => domain::error::ErrorCategory::Io,
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
        }
    }
}

pub(crate) fn prepare_infrastructure_graph(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
    cancel_token: &AtomicBool,
) -> Result<network_facts::PreparedNetworkFacts, InfrastructureProjectionError> {
    ensure_not_cancelled(cancel_token)?;
    let facts = network_facts::prepare_network_facts(connection, case_root, case_id)?;
    ensure_not_cancelled(cancel_token)?;
    Ok(facts)
}

fn ensure_not_cancelled(cancel_token: &AtomicBool) -> Result<(), InfrastructureProjectionError> {
    if cancel_token.load(Ordering::Relaxed) {
        Err(InfrastructureProjectionError::Cancelled)
    } else {
        Ok(())
    }
}

pub fn get_infrastructure_graph(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
) -> Result<InfrastructureGraph, persistence_sqlite::DbError> {
    use crate::case_projection_service::{cache, publication};
    let (vis, stamp) = publication::published_stamp(connection, case_root, &case_id.0)?;
    vis.require_readable()?;
    if let Some(stamp) = &stamp {
        let fingerprint = cache::infrastructure_topology_fingerprint(connection, &case_id.0)?;
        if let Some(cached) =
            cache::read_infrastructure_graph_cache(case_root, &case_id.0, stamp, &fingerprint)
        {
            vis.require_same(publication::visibility(connection, case_root, &case_id.0)?)?;
            return Ok(cached);
        }
    }
    let graph = compute_infrastructure_graph_live(connection, case_root, case_id)?;
    vis.require_same(publication::visibility(connection, case_root, &case_id.0)?)?;
    Ok(graph)
}

pub(crate) fn compute_infrastructure_graph_live(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
) -> Result<InfrastructureGraph, persistence_sqlite::DbError> {
    let mut network_diagnostics = Vec::new();
    let repo = InfrastructureGraphRepo::new(connection);
    let mut nodes = repo
        .list_nodes(&case_id.0)?
        .into_iter()
        .map(|node| InfrastructureGraphNode {
            id: node.id,
            domain: node.domain,
            kind: node.kind,
            name: node.name,
            status: node.status,
            confidence: node.confidence,
            provenance_json: node.provenance_json,
            source_ids: Vec::new(),
            evidence: Vec::new(),
            version: node.version,
        })
        .collect::<Vec<_>>();
    let mut edges = repo
        .list_edges(&case_id.0)?
        .into_iter()
        .map(|edge| InfrastructureGraphEdge {
            source_id: edge.source_id,
            target_id: edge.target_id,
            relation_kind: edge.relation_kind,
            confidence: edge.confidence,
            provenance_json: edge.provenance_json,
            evidence: Vec::new(),
        })
        .collect::<Vec<_>>();
    let network_facts =
        persistence_sqlite::repositories::InfrastructureNetworkFactRepo::new(connection)
            .list_for_case(&case_id.0)?
            .into_iter()
            .map(|fact| InfrastructureNetworkFact {
                id: fact.id,
                data_source_id: fact.data_source_id,
                environment_object_id: fact.environment_object_id,
                evidence_ref: fact.evidence_ref,
                source_path: fact.source_path,
                line_number: fact.line_number,
                fact_kind: fact.fact_kind,
                subject: fact.subject,
                value: fact.value,
                assertion_kind: fact.assertion_kind,
                confidence: fact.confidence,
                parser: fact.parser,
            })
            .collect::<Vec<_>>();
    structure_facts::append(connection, case_root, case_id, &mut nodes, &mut edges)?;
    storage_projection::append(connection, case_root, case_id, &mut nodes, &mut edges)?;
    provenance::enrich(&case_id.0, &mut nodes, &mut edges)?;
    network_projection::append(
        connection,
        case_id,
        &network_facts,
        &mut nodes,
        &mut edges,
        &mut network_diagnostics,
    )?;
    provenance::normalize(&mut nodes, &mut edges)?;
    Ok(InfrastructureGraph {
        nodes,
        edges,
        network_facts,
        network_diagnostics,
    })
}
