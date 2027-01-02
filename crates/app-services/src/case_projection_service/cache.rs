use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use domain::{
    analysis_query::CorrelationOverviewDto, infrastructure_graph::InfrastructureGraph, CaseId,
};
use persistence_sqlite::{
    repositories::{
        DataSourceRepo, InfrastructureGraphRepo, InfrastructureNetworkFactRepo, SourceRevisionRepo,
        StorageObjectRepo, TopologyScopeRepo,
    },
    CaseReadAccess, DbResult,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use super::publication::{ProjectionWriter, PublishedStamp};

const CACHE_VERSION: u32 = 1;
const INFRA_CACHE_FILE: &str = "indexes/infrastructure-graph.cache.json";
const OVERVIEW_CACHE_FILE: &str = "indexes/case-overview.cache.json";
const GRAPH_SNAPSHOT_CACHE_FILE: &str = "indexes/case-graph-snapshot.cache.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InfrastructureGraphCache {
    version: u32,
    case_id: String,
    generation: i64,
    input_identity: String,
    topology_fingerprint: String,
    graph: InfrastructureGraph,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CachedSourceFamilyCount {
    pub data_source_id: String,
    pub platform: String,
    pub family: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CachedCaseOverview {
    pub timeline_event_count: u64,
    pub source_artifact_family_counts: Vec<CachedSourceFamilyCount>,
    pub correlation_statistics: CorrelationOverviewDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaseOverviewCache {
    version: u32,
    case_id: String,
    generation: i64,
    input_identity: String,
    overview: CachedCaseOverview,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CachedSourceGraphTotals {
    pub total_nodes: u64,
    pub total_edges: u64,
    pub node_count_by_type: HashMap<String, u64>,
    pub edge_count_by_type: HashMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaseGraphSnapshotCache {
    version: u32,
    case_id: String,
    projection_version: String,
    source_manifest: String,
    totals: CachedSourceGraphTotals,
}

pub(crate) fn infrastructure_topology_fingerprint(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> DbResult<String> {
    let mut h = blake3::Hasher::new();
    hash_str(&mut h, "infrastructure-topology-v1");
    hash_str(&mut h, case_id);
    let infra = InfrastructureGraphRepo::new(conn);
    for node in infra.list_nodes(case_id)? {
        for field in [
            node.id.as_str(),
            node.domain.as_str(),
            node.kind.as_str(),
            node.name.as_str(),
            node.status.as_str(),
            node.confidence.as_str(),
            node.provenance_json.as_str(),
            node.version.as_deref().unwrap_or(""),
        ] {
            hash_str(&mut h, field);
        }
    }
    hash_str(&mut h, "#edges");
    for edge in infra.list_edges(case_id)? {
        for field in [
            edge.source_id.as_str(),
            edge.target_id.as_str(),
            edge.relation_kind.as_str(),
            edge.confidence.as_str(),
            edge.provenance_json.as_str(),
        ] {
            hash_str(&mut h, field);
        }
    }
    hash_network_and_storage(conn, case_id, &mut h)?;
    Ok(h.finalize().to_hex().to_string())
}

fn hash_network_and_storage(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    h: &mut blake3::Hasher,
) -> DbResult<()> {
    hash_str(h, "#facts");
    let facts = InfrastructureNetworkFactRepo::new(conn);
    for fact in facts.list_for_case(case_id)? {
        hash_str(h, &fact.id);
        hash_str(h, &fact.data_source_id);
        hash_str(h, &fact.environment_object_id);
        hash_str(h, &fact.fact_kind);
        hash_str(h, &fact.subject);
        hash_str(h, &fact.value);
        hash_str(h, &fact.confidence);
        h.update(&fact.line_number.to_le_bytes());
    }
    hash_str(h, "#hosts");
    for (host, source) in facts.list_host_sources(case_id)? {
        hash_str(h, &host);
        hash_str(h, &source);
    }
    hash_str(h, "#memberships");
    for m in TopologyScopeRepo::new(conn).case_memberships(case_id)? {
        for field in [
            m.scope_id.as_str(),
            m.scope_kind.as_str(),
            m.scope_name.as_str(),
            m.data_source_id.as_str(),
            m.confidence.as_str(),
            m.provenance_json.as_str(),
        ] {
            hash_str(h, field);
        }
    }
    hash_str(h, "#sources");
    for (source, storage) in
        DataSourceRepo::new(conn).find_by_case_with_storage(&CaseId(case_id.into()))?
    {
        hash_str(h, &source.id.0);
        hash_str(h, &source.name);
        hash_str(h, &source.kind.to_string());
        hash_str(h, &storage.import_state);
    }
    hash_str(h, "#lvm");
    for m in StorageObjectRepo::new(conn).lvm_members(case_id)? {
        for field in [
            m.source.as_str(),
            m.parent.as_str(),
            m.pv_id.as_str(),
            m.pv_uuid.as_str(),
            m.vg_id.as_str(),
            m.vg_name.as_str(),
            m.lv_id.as_str(),
            m.lv_name.as_str(),
        ] {
            hash_str(h, field);
        }
    }
    hash_str(h, "#parents");
    for p in SourceRevisionRepo::new(conn).derivation_parents(case_id)? {
        hash_str(h, &p.derived_source_id);
        hash_str(h, &p.parent_source_id);
        h.update(&p.parent_revision.to_le_bytes());
    }
    Ok(())
}

pub(crate) fn read_infrastructure_graph_cache(
    root: &Path,
    case_id: &str,
    stamp: &PublishedStamp,
    topology_fingerprint: &str,
) -> Option<InfrastructureGraph> {
    let cached: InfrastructureGraphCache = read_json(&root.join(INFRA_CACHE_FILE))?;
    (cached.version == CACHE_VERSION
        && cached.case_id == case_id
        && cached.generation == stamp.generation
        && cached.input_identity == stamp.input_identity
        && cached.topology_fingerprint == topology_fingerprint)
        .then_some(cached.graph)
}

pub(crate) fn write_infrastructure_graph_cache(
    writer: &ProjectionWriter<'_>,
    case_id: &str,
    stamp: &PublishedStamp,
    topology_fingerprint: &str,
    graph: &InfrastructureGraph,
) -> std::io::Result<()> {
    write_json_atomic(
        &writer.root().join(INFRA_CACHE_FILE),
        &InfrastructureGraphCache {
            version: CACHE_VERSION,
            case_id: case_id.to_owned(),
            generation: stamp.generation,
            input_identity: stamp.input_identity.clone(),
            topology_fingerprint: topology_fingerprint.to_owned(),
            graph: graph.clone(),
        },
    )
}

pub(crate) fn read_case_overview_cache(
    root: &Path,
    case_id: &str,
    stamp: &PublishedStamp,
) -> Option<CachedCaseOverview> {
    let cached: CaseOverviewCache = read_json(&root.join(OVERVIEW_CACHE_FILE))?;
    (cached.version == CACHE_VERSION
        && cached.case_id == case_id
        && cached.generation == stamp.generation
        && cached.input_identity == stamp.input_identity)
        .then_some(cached.overview)
}

pub(crate) fn write_case_overview_cache(
    writer: &ProjectionWriter<'_>,
    case_id: &str,
    stamp: &PublishedStamp,
    overview: &CachedCaseOverview,
) -> std::io::Result<()> {
    write_json_atomic(
        &writer.root().join(OVERVIEW_CACHE_FILE),
        &CaseOverviewCache {
            version: CACHE_VERSION,
            case_id: case_id.to_owned(),
            generation: stamp.generation,
            input_identity: stamp.input_identity.clone(),
            overview: overview.clone(),
        },
    )
}

pub(crate) fn read_case_graph_snapshot_cache(
    root: &Path,
    case_id: &str,
    projection_version: &str,
    source_manifest: &str,
) -> Option<CachedSourceGraphTotals> {
    let cached: CaseGraphSnapshotCache = read_json(&root.join(GRAPH_SNAPSHOT_CACHE_FILE))?;
    (cached.version == CACHE_VERSION
        && cached.case_id == case_id
        && cached.projection_version == projection_version
        && cached.source_manifest == source_manifest)
        .then_some(cached.totals)
}

pub(crate) fn write_case_graph_snapshot_cache(
    writer: &ProjectionWriter<'_>,
    case_id: &str,
    projection_version: &str,
    source_manifest: &str,
    totals: &CachedSourceGraphTotals,
) -> std::io::Result<()> {
    write_json_atomic(
        &writer.root().join(GRAPH_SNAPSHOT_CACHE_FILE),
        &CaseGraphSnapshotCache {
            version: CACHE_VERSION,
            case_id: case_id.to_owned(),
            projection_version: projection_version.to_owned(),
            source_manifest: source_manifest.to_owned(),
            totals: totals.clone(),
        },
    )
}

fn hash_str(h: &mut blake3::Hasher, value: &str) {
    h.update(&(value.len() as u64).to_le_bytes());
    h.update(value.as_bytes());
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = tmp_path(path);
    let encoded = serde_json::to_vec(value)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&encoded)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn tmp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("projection-cache");
    path.with_file_name(format!("{name}.tmp.{}", std::process::id()))
}
