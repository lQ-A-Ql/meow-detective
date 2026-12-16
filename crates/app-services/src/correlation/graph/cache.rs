use super::super::CorrelationError;
use domain::analysis_query::CorrelationSnapshot;
use persistence_source::repositories::correlation_repo;
use persistence_source::store::{ArtifactRecordStore, CatalogRecordStore, TimelineRecordStore};
use persistence_source::SourceReadAccess;
use sha2::{Digest, Sha256};

pub(super) struct CachedSnapshot {
    pub snapshot_json: String,
    pub artifact_hash: String,
}

pub(super) fn get_cached_snapshot(
    conn: &(impl SourceReadAccess + ?Sized),
    case_id: &str,
) -> Result<Option<CachedSnapshot>, CorrelationError> {
    let cached = correlation_repo::get_correlation_snapshot_cache(conn, case_id)
        .map_err(|error| CorrelationError::Other(error.to_string()))?;
    Ok(cached.map(|item| CachedSnapshot {
        snapshot_json: item.snapshot_json,
        artifact_hash: item.artifact_hash,
    }))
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

pub fn invalidate_correlation_cache(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    case_id: &str,
) -> Result<(), CorrelationError> {
    correlation_repo::clear_correlation_cache(conn, case_id).map_err(|error| {
        CorrelationError::Other(format!("invalidate correlation cache: {error}"))
    })?;
    Ok(())
}

pub(super) fn artifact_generation_key(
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
    let mut generation = Sha256::new();
    generation.update(path.as_os_str().as_encoded_bytes());
    if let Some(seal) =
        persistence_source::store::generation::read_generation_seal_bytes_from_read(&source)
            .map_err(|error| CorrelationError::Other(error.to_string()))?
    {
        generation.update(seal);
    }
    Ok(format!(
        "v2:{artifact}:{timeline}:{catalog}:{:x}",
        generation.finalize()
    ))
}

pub(super) fn resolve_case_id(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<Option<String>, CorrelationError> {
    correlation_repo::resolve_case_id(conn)
        .map_err(|error| CorrelationError::Other(format!("resolve case_id: {error}")))
}
