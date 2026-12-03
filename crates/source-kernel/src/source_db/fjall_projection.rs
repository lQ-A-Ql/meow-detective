use super::{open_registered_fjall_source_read_only, DataSourceId, FjallStorageRuntimeError};
use std::path::Path;

pub struct SourceProjectionCounts {
    pub files: u64,
    pub artifacts: u64,
    pub timeline: u64,
}

pub fn ready_source_counts(
    connection: &rusqlite::Connection,
    data_source_id: &DataSourceId,
) -> Result<SourceProjectionCounts, FjallStorageRuntimeError> {
    let store = persistence_source::detail::require_source_store(connection)
        .map_err(FjallStorageRuntimeError::Control)?;
    let source =
        crate::storage_runtime::ReadOnlyStorageRuntime::open(store.database().path())?.source();
    let snapshot = source.snapshot();
    source.require_projection_complete(&snapshot, &data_source_id.0)?;
    Ok(SourceProjectionCounts {
        files: source.catalog_count(&snapshot, &data_source_id.0)?,
        artifacts: source.artifact_count(&snapshot, &data_source_id.0)?,
        timeline: source.timeline_count_by_time(&snapshot, &data_source_id.0, None, None)?,
    })
}

pub fn ready_source_catalog_count(
    case_root: &Path,
    data_source_id: &DataSourceId,
) -> Result<u64, FjallStorageRuntimeError> {
    let source = open_registered_fjall_source_read_only(case_root, data_source_id)?;
    let snapshot = source.snapshot();
    source.require_projection_complete(&snapshot, &data_source_id.0)?;
    source.catalog_count(&snapshot, &data_source_id.0)
}

pub fn ready_source_timeline_count(
    case_root: &Path,
    data_source_id: &DataSourceId,
) -> Result<u64, FjallStorageRuntimeError> {
    let source = open_registered_fjall_source_read_only(case_root, data_source_id)?;
    let snapshot = source.snapshot();
    source.require_projection_complete(&snapshot, &data_source_id.0)?;

    let count = source.timeline_count_by_time(&snapshot, &data_source_id.0, None, None)?;
    Ok(count)
}

pub fn ready_source_artifact_count(
    case_root: &Path,
    data_source_id: &DataSourceId,
) -> Result<u64, FjallStorageRuntimeError> {
    let source = open_registered_fjall_source_read_only(case_root, data_source_id)?;
    let snapshot = source.snapshot();
    source.require_projection_complete(&snapshot, &data_source_id.0)?;
    source.artifact_count(&snapshot, &data_source_id.0)
}
