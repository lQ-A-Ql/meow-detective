use super::staging_support::done_partition;
use crate::staging::{
    get_staging_meta, open_partition_staging, set_staging_meta, ImportPhase, StagingManifest,
};
use domain::EntryType;
use persistence_source::staging::StagingRepo;
use persistence_source::test_fixtures;
use persistence_source::test_fixtures::StagingFile;

#[test]
fn staging_manifest_serialization_roundtrip() {
    let manifest = StagingManifest::create("ds-1", "/evidence/disk.E01", "E01");
    assert_eq!(manifest.phase, ImportPhase::Enumerating);
    assert!(manifest.partitions.is_empty());

    let json = serde_json::to_string(&manifest).unwrap();
    let decoded: StagingManifest = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.data_source_id, "ds-1");
}

#[test]
fn staging_manifest_atomic_save_and_load_roundtrip() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mut manifest = StagingManifest::create("ds-save", "/evidence/test.E01", "E01");
    manifest
        .partitions
        .push(done_partition(0, "Partition 0", 42));
    manifest.save(tmp.path()).unwrap();

    let loaded = StagingManifest::load(tmp.path(), "ds-save")
        .unwrap()
        .unwrap();
    assert_eq!(loaded.partitions.len(), 1);
    assert_eq!(loaded.partitions[0].file_count, 42);
}

#[test]
fn staging_schema_supports_rows_and_metadata() {
    let tmp = tempfile::TempDir::new().unwrap();
    let conn = open_partition_staging(tmp.path(), "ds-schema", 0).unwrap();
    test_fixtures::insert_file(
        &conn,
        &StagingFile::new(
            "f1",
            "ds-schema",
            "/test/file.txt",
            "file.txt",
            EntryType::File,
        ),
    )
    .unwrap();
    set_staging_meta(&conn, "status", "done").unwrap();

    assert_eq!(StagingRepo::staging_db_row_count(&conn).unwrap(), 1);
    assert_eq!(
        get_staging_meta(&conn, "status").unwrap().as_deref(),
        Some("done")
    );
    assert_eq!(get_staging_meta(&conn, "missing").unwrap(), None);
}

#[test]
fn staging_enum_bulk_schema_has_no_secondary_indexes() {
    let tmp = tempfile::TempDir::new().unwrap();
    let conn = open_partition_staging(tmp.path(), "ds-index", 0).unwrap();
    let indexes = test_fixtures::index_names(&conn).unwrap();

    for forbidden in [
        "idx_staging_parent",
        "idx_staging_path",
        "idx_staging_data_source",
    ] {
        assert!(!indexes.iter().any(|index| index == forbidden));
    }
}

#[test]
fn staging_connections_use_bounded_single_writer_pragmas() {
    let tmp = tempfile::TempDir::new().unwrap();
    let conn = open_partition_staging(tmp.path(), "ds-pragmas", 0).unwrap();
    let policy = conn.connection_policy().unwrap();

    assert_eq!(policy.journal_mode, "wal");
    assert_eq!(policy.synchronous, 0);
    assert_eq!(policy.temp_store, 1);
    assert_eq!(policy.foreign_keys, 1);
    assert_eq!(policy.cache_size, -(16 * 1024));
    assert_eq!(policy.locking_mode, "normal");
}

#[test]
fn staging_reserves_the_page_cache_before_creating_the_database() {
    use source_kernel::resources::{ResourceError, ResourcePool, Resources, MIB};

    let tmp = tempfile::TempDir::new().unwrap();
    {
        let pool = ResourcePool::new(Resources {
            bytes: 8 * MIB,
            ..Default::default()
        });
        let _scope = pool.enter();
        let Err(error) = open_partition_staging(tmp.path(), "cache-lease", 0) else {
            panic!("insufficient cache budget must fail before opening the database");
        };
        assert!(matches!(
            ResourceError::find(&error),
            Some(ResourceError::Limit { .. })
        ));
        assert_eq!(pool.snapshot().0.bytes, 0);
        assert!(!tmp.path().join("staging").exists());
    }
    let pool = ResourcePool::new(Resources {
        bytes: 16 * MIB,
        ..Default::default()
    });
    let _scope = pool.enter();
    let conn = open_partition_staging(tmp.path(), "cache-lease", 0).unwrap();
    assert_eq!(pool.snapshot().0.bytes, 16 * MIB);
    drop(conn);
    assert_eq!(pool.snapshot().0.bytes, 0);
}
