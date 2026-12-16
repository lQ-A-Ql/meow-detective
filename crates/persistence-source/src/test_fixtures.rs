//! Low-level storage fixture primitives and opt-in semantic test helpers.

pub use persistence_fjall::{
    clone_catalog_generation_with_control, clone_verified_generation_with_control, decode_key,
    encode_key, timeline_projection_marker_envelope, DatabaseConfig, KeyPart, KeyspaceName,
    ScanBounds, VersionedEnvelope, WriteAction, SOURCE_BUILD_DIRECTORY_PREFIX,
    SOURCE_GENERATION_MANIFEST_FILE, SOURCE_GENERATION_SEAL_FILE,
};

#[cfg(feature = "test-support")]
use crate::session::{read_conn, write_conn};
#[cfg(feature = "test-support")]
use crate::{SourceReadAccess, SourceReadSession, SourceWriteAccess, SourceWriteSession};
#[cfg(feature = "test-support")]
use persistence_sqlite::{DbError, DbResult};

#[cfg(feature = "test-support")]
pub(crate) mod app_services;
#[cfg(feature = "test-support")]
pub(crate) mod evidence_access;
#[cfg(feature = "test-support")]
pub(crate) mod import_analysis;
#[cfg(feature = "test-support")]
mod wal_observation;
#[cfg(feature = "test-support")]
pub use wal_observation::{populate_wal_observation, wal_observation_session};
#[cfg(feature = "test-support")]
mod desktop;
#[cfg(feature = "test-support")]
mod observation;
#[cfg(feature = "test-support")]
pub use desktop::{
    bluestore_semantic_row_counts, bluestore_semantic_scan, completed_timeline_projection_count,
    source_database_health, BluestoreSemanticRowCounts, SourceDatabaseHealth,
};
#[cfg(feature = "test-support")]
pub use observation::{
    attach_source_scope_query_observer, SourceScopeQueryCounts, SourceScopeQueryObserver,
};

#[cfg(feature = "test-support")]
pub use crate::staging::test_fixtures::merge::{
    index_names, source_attached_database_names, source_detail_table_count,
};
#[cfg(feature = "test-support")]
pub use crate::staging::test_fixtures::ntfs::{
    cancel_on_path_insert, clear_commit_failure, fail_commit_after_record, is_disk_full,
    limit_additional_pages, reject_completion, reject_fact_inserts, reject_fact_path_updates,
    restore_page_limit,
};
#[cfg(feature = "test-support")]
pub use crate::staging::test_fixtures::{
    attached_database_names, file, file_count, files, in_memory, insert_file,
    nonempty_media_target, ntfs_count, ntfs_paths, ntfs_records, tree_shape, NtfsPath, NtfsRecord,
    StagingFile, StagingTreeShape,
};
#[cfg(feature = "test-support")]
pub use app_services::continuation::{write_chromium_history, ChromiumHistoryRow};
#[cfg(feature = "test-support")]
pub use app_services::integration::case_state::{
    ordinary_detail_table_count, remove_finalized_marker, remove_latest_source_migration,
    verified_generation_manifest,
};
#[cfg(feature = "test-support")]
pub use app_services::integration::catalog::{
    bounded_extraction_candidates, catalog_counts, child_name_count, emulation_bypass_candidates,
    retain_catalog_partition, root_child_name_count, CatalogCounts,
};
#[cfg(feature = "test-support")]
pub use app_services::integration::ceph::{
    downgrade_namespace_capability, graph_node_count as ceph_graph_node_count,
    increment_metadata_object_count, journal_payload_column_counts, registered_source_count,
    reject_carving_graph_nodes, replace_dentry_parent, replace_metadata_semantic_digest,
    replace_namespace_assembly_digest,
};
#[cfg(feature = "test-support")]
pub use app_services::linux_e01::{
    artifact_count_by_type, catalog_counts as linux_catalog_counts, count_file_children_named,
    count_linux_artifact_source_paths_with_suffix, count_paths_containing,
    count_visible_roots_named, find_largest_file, find_shortest_file_with_suffix,
    LinuxCatalogCounts, LinuxCatalogSnapshot,
};
#[cfg(feature = "test-support")]
pub use app_services::support::benchmark::{
    configure_graph_normalizer, graph_fingerprint, graph_rows, BenchmarkValue, GraphQuery,
    SearchIdSorter,
};
#[cfg(feature = "test-support")]
pub use app_services::support::browser::{create_chromium_history, ChromiumVisit};
#[cfg(feature = "test-support")]
pub use app_services::support::ceph_inventory::{source_with_metadata_objects, INVENTORY, SOURCE};
#[cfg(feature = "test-support")]
pub use app_services::support::cephfs_journal_persistence::{
    insert_journal_object, seed_journal_source_chain,
};
#[cfg(feature = "test-support")]
pub use app_services::support::cephfs_object_reader::seed_object_reader_control_plane;
#[cfg(feature = "test-support")]
pub use app_services::support::{
    configure_timeline_diagnostic, graph_node_count, reset_analysis_trial,
    set_timeline_graph_insert_failure,
};
#[cfg(feature = "test-support")]
pub use app_services::timeline::{journal_mode, use_delete_journal};
#[cfg(feature = "test-support")]
pub use app_services::unit::{
    cached_artifact_ids, correlation_cache, corrupt_artifact_type_counts, delete_artifact,
    graph_node_count as unit_graph_node_count, legacy_detail_table_count, mark_projection_complete,
    seal_artifacts, seal_metadata_catalog, set_graph_edge_provenance, ArtifactTypeCountState,
};
#[cfg(feature = "test-support")]
pub use evidence_access::{
    corrupt_directory_locator, delete_source_metadata, reject_locator_rewrites,
};
#[cfg(feature = "test-support")]
pub use import_analysis::RetainedAnalysisWorker;

#[cfg(feature = "test-support")]
#[derive(Debug, serde::Serialize)]
pub struct ConnectionPolicy {
    pub page_size: i64,
    pub cache_size: i64,
    pub synchronous: i64,
    pub wal_autocheckpoint: i64,
    pub temp_store: i64,
    pub query_only: bool,
    pub journal_mode: String,
}

#[cfg(feature = "test-support")]
pub fn connection_policy(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<ConnectionPolicy> {
    let conn = read_conn(access);
    Ok(ConnectionPolicy {
        page_size: conn.pragma_query_value(None, "page_size", |r| r.get(0))?,
        cache_size: conn.pragma_query_value(None, "cache_size", |r| r.get(0))?,
        synchronous: conn.pragma_query_value(None, "synchronous", |r| r.get(0))?,
        wal_autocheckpoint: conn.pragma_query_value(None, "wal_autocheckpoint", |r| r.get(0))?,
        temp_store: conn.pragma_query_value(None, "temp_store", |r| r.get(0))?,
        query_only: conn.pragma_query_value(None, "query_only", |r| r.get(0))?,
        journal_mode: conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?,
    })
}

#[cfg(feature = "test-support")]
pub fn disable_busy_wait(access: &(impl SourceWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(access).busy_timeout(std::time::Duration::ZERO)?;
    Ok(())
}

#[cfg(feature = "test-support")]
pub fn passive_checkpoint(access: &(impl SourceWriteAccess + ?Sized)) -> DbResult<(u32, u64, u64)> {
    Ok(
        write_conn(access).query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?,
    )
}

#[cfg(feature = "test-support")]
pub fn probe_read_only_write(access: &SourceReadSession) -> DbResult<()> {
    read_conn(access).execute(
        "INSERT INTO source_meta(key,value) VALUES('readonly-probe','1')",
        [],
    )?;
    Ok(())
}

#[cfg(feature = "test-support")]
pub fn source_control_changes(access: &(impl SourceReadAccess + ?Sized)) -> u64 {
    read_conn(access).total_changes()
}
#[cfg(feature = "test-support")]
pub fn source_control_is_read_only(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<bool> {
    Ok(read_conn(access).is_readonly("main")?)
}

#[cfg(feature = "test-support")]
pub fn bare_source_session() -> DbResult<SourceWriteSession> {
    Ok(SourceWriteSession::from_connection(
        rusqlite::Connection::open_in_memory()?,
    ))
}

#[cfg(feature = "test-support")]
pub fn remove_source_identity(access: &(impl SourceWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(access).execute("DELETE FROM source_meta WHERE key='data_source_id'", [])?;
    Ok(())
}

#[cfg(feature = "test-support")]
pub fn set_source_kind(
    access: &(impl SourceWriteAccess + ?Sized),
    id: &domain::DataSourceId,
    kind: domain::DataSourceKind,
) -> DbResult<()> {
    let value = serde_json::to_value(kind).map_err(|e| DbError::System(e.to_string()))?;
    let value = value
        .as_str()
        .ok_or_else(|| DbError::System("source kind is not text".into()))?;
    write_conn(access).execute(
        "UPDATE data_sources SET kind=?1 WHERE id=?2",
        rusqlite::params![value, id.0],
    )?;
    Ok(())
}

#[cfg(feature = "test-support")]
pub fn count_analysis_checkpoints(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(read_conn(access).query_row(
        "SELECT COUNT(*) FROM source_meta WHERE key GLOB 'analysis_candidate_scan:*'",
        [],
        |r| r.get(0),
    )?)
}

#[cfg(feature = "test-support")]
pub fn clear_analysis_candidate_scan_checkpoints(
    access: &(impl SourceWriteAccess + ?Sized),
) -> DbResult<()> {
    write_conn(access).execute(
        "DELETE FROM source_meta WHERE key GLOB 'analysis_candidate_scan:*'",
        [],
    )?;
    Ok(())
}

#[cfg(feature = "test-support")]
pub fn remove_complete_analysis_checkpoints(
    access: &(impl SourceWriteAccess + ?Sized),
) -> DbResult<()> {
    write_conn(access).execute(
        "DELETE FROM source_meta WHERE key GLOB 'analysis_candidate_scan:complete:*'",
        [],
    )?;
    Ok(())
}

#[cfg(feature = "test-support")]
pub fn assert_detail_tables_absent(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<bool> {
    Ok(!read_conn(access).query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name IN ('artifacts','file_entries','timeline_events'))",[],|r|r.get::<_,bool>(0))?)
}

#[cfg(feature = "test-support")]
pub fn set_analysis_control_commit_failure(
    access: &(impl SourceWriteAccess + ?Sized),
    enabled: bool,
) -> DbResult<()> {
    let conn = write_conn(access);
    conn.execute_batch("DROP TRIGGER IF EXISTS fixture_reject_analysis_control;")?;
    if enabled {
        conn.execute_batch("CREATE TRIGGER fixture_reject_analysis_control BEFORE INSERT ON source_meta WHEN NEW.key GLOB 'analysis_candidate_scan:*' BEGIN SELECT RAISE(ABORT,'analysis control commit failure'); END;")?;
    }
    Ok(())
}

#[cfg(feature = "test-support")]
pub fn count_diagnostic_analysis_checkpoints(
    access: &(impl SourceReadAccess + ?Sized),
) -> DbResult<u64> {
    Ok(read_conn(access).query_row(
        "SELECT COUNT(*) FROM source_meta WHERE key GLOB 'analysis_candidate_scan:diagnostic:*'",
        [],
        |r| r.get(0),
    )?)
}

#[cfg(feature = "test-support")]
pub fn count_clean_analysis_checkpoints(
    access: &(impl SourceReadAccess + ?Sized),
) -> DbResult<u64> {
    Ok(read_conn(access).query_row(
        "SELECT COUNT(*) FROM source_meta WHERE key GLOB 'analysis_candidate_scan:clean:*'",
        [],
        |r| r.get(0),
    )?)
}

#[cfg(feature = "test-support")]
pub fn count_complete_analysis_checkpoints(
    access: &(impl SourceReadAccess + ?Sized),
) -> DbResult<u64> {
    Ok(read_conn(access).query_row(
        "SELECT COUNT(*) FROM source_meta WHERE key GLOB 'analysis_candidate_scan:complete:*'",
        [],
        |r| r.get(0),
    )?)
}

#[cfg(feature = "test-support")]
pub fn remove_native_catalog_publication_result(
    access: &(impl SourceWriteAccess + ?Sized),
) -> DbResult<()> {
    write_conn(access).execute(
        "DELETE FROM source_meta WHERE key='native-catalog:publication-result:v1'",
        [],
    )?;
    Ok(())
}

#[cfg(feature = "test-support")]
#[cfg(test)]
#[path = "../tests/unit/checkpoint_fixture_prefix.rs"]
mod tests;
