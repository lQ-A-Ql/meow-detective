use super::super::CorrelationError;
use domain::analysis_query::CorrelationSnapshot;
use persistence_source::repositories as correlation_repo;
use persistence_source::store::{ArtifactRecordStore, CatalogRecordStore, TimelineRecordStore};
use persistence_source::SourceReadAccess;

pub(super) enum SnapshotLookup {
    Cached(CorrelationSnapshot),
    Missing {
        case_id: String,
        artifact_hash: String,
    },
    Unbound,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CachedOverviewSummary {
    #[serde(default)]
    pub nodes: Vec<serde::de::IgnoredAny>,
    #[serde(default)]
    pub edges: Vec<serde::de::IgnoredAny>,
    #[serde(default)]
    pub leads: Vec<super::super::coverage::LeadCoverageItem>,
    #[serde(default)]
    pub clusters: Vec<super::super::coverage::ClusterCoverageItem>,
}

pub(super) enum OverviewLookup {
    Cached(CachedOverviewSummary),
    Missing,
    Unbound,
}

pub(super) fn lookup_overview(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<OverviewLookup, CorrelationError> {
    if persistence_source::control::source_id(conn)?.is_none() {
        return Ok(OverviewLookup::Unbound);
    }
    let Some(case_id) = correlation_repo::resolve_case_id(conn)
        .map_err(|error| CorrelationError::Other(format!("resolve case_id: {error}")))?
    else {
        return Ok(OverviewLookup::Unbound);
    };
    let artifact_hash = artifact_generation_key(conn)?;
    let cached = correlation_repo::get_correlation_snapshot_cache(conn, &case_id)
        .map_err(|error| CorrelationError::Other(error.to_string()))?;
    let Some(row) = cached.filter(|row| row.artifact_hash == artifact_hash) else {
        return Ok(OverviewLookup::Missing);
    };
    let summary: CachedOverviewSummary =
        serde_json::from_str(&row.snapshot_json).map_err(|error| {
            CorrelationError::Other(format!("deserialize cached overview: {error}"))
        })?;
    Ok(OverviewLookup::Cached(summary))
}

pub(super) fn lookup(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<SnapshotLookup, CorrelationError> {
    if persistence_source::control::source_id(conn)?.is_none() {
        return Ok(SnapshotLookup::Unbound);
    }
    let Some(case_id) = correlation_repo::resolve_case_id(conn)
        .map_err(|error| CorrelationError::Other(format!("resolve case_id: {error}")))?
    else {
        return Ok(SnapshotLookup::Unbound);
    };
    let artifact_hash = artifact_generation_key(conn)?;
    let cached = correlation_repo::get_correlation_snapshot_cache(conn, &case_id)
        .map_err(|error| CorrelationError::Other(error.to_string()))?;
    let Some(row) = cached.filter(|row| row.artifact_hash == artifact_hash) else {
        return Ok(SnapshotLookup::Missing {
            case_id,
            artifact_hash,
        });
    };
    let mut snapshot: CorrelationSnapshot =
        serde_json::from_str(&row.snapshot_json).map_err(|error| {
            CorrelationError::Other(format!("deserialize cached snapshot: {error}"))
        })?;
    snapshot.generated_at = chrono::Utc::now().to_rfc3339();
    Ok(SnapshotLookup::Cached(snapshot))
}

pub(super) fn store_cached_snapshot(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    case_id: &str,
    snapshot: &CorrelationSnapshot,
    artifact_hash: &str,
) -> Result<(), CorrelationError> {
    let json = serde_json::to_string(snapshot).map_err(|error| {
        CorrelationError::Other(format!("serialize snapshot for cache: {error}"))
    })?;
    correlation_repo::store_correlation_snapshot_cache(
        conn,
        case_id,
        &json,
        &snapshot.generated_at,
        artifact_hash,
    )
    .map_err(|error| CorrelationError::Other(format!("store cached snapshot: {error}")))?;
    Ok(())
}

#[cfg(feature = "test-fixtures")]
pub fn invalidate_correlation_cache(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    case_id: &str,
) -> Result<(), CorrelationError> {
    correlation_repo::clear_correlation_cache(conn, case_id).map_err(|error| {
        CorrelationError::Other(format!("invalidate correlation cache: {error}"))
    })?;
    Ok(())
}

fn artifact_generation_key(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<String, CorrelationError> {
    let source = persistence_source::runtime::require_source_store(conn)?;
    let snapshot = source.read_snapshot();
    let artifact = ArtifactRecordStore::from_read_handle(&source)
        .cursor_revision(&snapshot)
        .map_err(|error| CorrelationError::Other(error.to_string()))?;
    let timeline = TimelineRecordStore::from_read_handle(&source)
        .cursor_revision(&snapshot)
        .map_err(|error| CorrelationError::Other(error.to_string()))?;
    let catalog = CatalogRecordStore::from_read_handle(&source)
        .cursor_revision(&snapshot)
        .map_err(|error| CorrelationError::Other(error.to_string()))?;
    let path = source.path();
    let mut generation = blake3::Hasher::new();
    generation.update(path.as_os_str().as_encoded_bytes());
    if let Some(seal) = persistence_source::store::read_generation_seal_bytes_from_read(&source)
        .map_err(|error| CorrelationError::Other(error.to_string()))?
    {
        generation.update(&seal);
    }
    Ok(format!(
        "blake3:{artifact}:{timeline}:{catalog}:{}",
        generation.finalize().to_hex()
    ))
}
