use super::*;
use domain::{DataSourceId, FileEntryId};
use persistence_source::control::{
    checkpoint_source_db, open_registered_source_db, open_source_db, registered_source_index_dir,
    safe_case_relative_path, safe_existing_case_path, source_db_path, source_dir, GlobalFileId,
};
use persistence_source::publication::{
    discard_source_build_db, finalize_source_build_db, open_fresh_source_build_db,
    publish_source_build_db, source_build_db_path, SOURCE_BUILD_WAL_AUTOCHECKPOINT_PAGES,
};
use persistence_source::repositories::source_meta_repo::SourceMetaRepo;
use persistence_source::{SourceReadSession, SourceWriteSession};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::CaseWriteSession;
use std::path::{Path, PathBuf};

mod connection_policy;
mod source_write_admission;

fn case_connection() -> CaseWriteSession {
    let connection = CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    connection
}

#[test]
fn global_file_id_round_trips() {
    let global = GlobalFileId::new(
        DataSourceId("ds-1".to_string()),
        FileEntryId("mft:0:42".to_string()),
    );

    let encoded = global.encode();
    assert_eq!(encoded.0, "ds:ds-1:mft:0:42");
    assert_eq!(GlobalFileId::parse(&encoded).unwrap(), global);
}

#[test]
fn global_file_id_rejects_unscoped_ids() {
    let err = GlobalFileId::parse(&FileEntryId("mft:0:42".to_string())).unwrap_err();

    assert!(err.to_string().contains("not a source-scoped id"));
}

#[test]
fn global_file_id_rejects_unsafe_source_ids() {
    for value in [
        "ds:../outside:mft:0:42",
        "ds:bad/source:mft:0:42",
        "ds:bad source:mft:0:42",
    ] {
        let err = GlobalFileId::parse(&FileEntryId(value.to_string())).unwrap_err();
        assert!(err.to_string().contains("invalid source id"));
    }
}

#[test]
fn opening_source_db_rejects_an_unsafe_storage_id() {
    let root = tempfile::TempDir::new().unwrap();
    let error = open_source_db(root.path(), &DataSourceId("../outside".to_string()))
        .expect_err("unsafe source id must not create a case-managed database");
    assert!(error.to_string().contains("case-managed directory"));
}

#[test]
fn source_directory_never_uses_an_unsafe_id_as_a_path_component() {
    let root = Path::new("D:/cases/case-1");
    let path = source_dir(root, &DataSourceId("../outside".to_string()));
    assert!(path.starts_with(root.join("sources")));
    assert!(!path.to_string_lossy().contains("..\\outside"));
}

#[test]
fn safe_case_relative_path_rejects_escape_paths() {
    let case_root = Path::new("D:/cases/case-1");

    for rel_path in ["../outside/source.db", "/tmp/source.db", "C:/tmp/source.db"] {
        let err = safe_case_relative_path(case_root, rel_path).unwrap_err();
        assert!(err.to_string().contains("escapes the case directory"));
    }

    assert_eq!(
        safe_case_relative_path(case_root, "sources/ds-1/source.db").unwrap(),
        case_root.join("sources/ds-1/source.db")
    );
}

#[test]
fn safe_existing_case_path_rejects_canonical_escape() {
    let case_root = tempfile::TempDir::new().unwrap();
    let outside = tempfile::NamedTempFile::new().unwrap();
    let inside = case_root.path().join("source.db");
    std::fs::write(&inside, b"sqlite").unwrap();

    let allowed = safe_existing_case_path(case_root.path(), &inside).unwrap();
    assert!(allowed.starts_with(case_root.path().canonicalize().unwrap()));

    let err = safe_existing_case_path(case_root.path(), outside.path()).unwrap_err();
    assert!(err.to_string().contains("escapes the case directory"));
}

#[test]
fn registered_source_index_dir_requires_a_safe_registered_path() {
    let tmp = tempfile::TempDir::new().unwrap();
    let case_conn = case_connection();
    persistence_sqlite::test_fixtures::insert_case(&case_conn, "case-1", "Case").unwrap();
    let ds = domain::DataSource {
        id: DataSourceId("ds-index".to_string()),
        name: "Indexed Source".to_string(),
        kind: domain::DataSourceKind::Raw,
        source_path: std::path::PathBuf::from("D:/source.raw"),
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(&ds.id.0, Some("linux"), None);
    storage.index_rel_path = None;
    DataSourceRepo::new(&case_conn)
        .insert_with_storage(&domain::CaseId("case-1".to_string()), &ds, &storage)
        .unwrap();

    let missing = registered_source_index_dir(&case_conn, tmp.path(), &ds.id).unwrap_err();
    assert!(missing.to_string().contains("missing search index path"));

    persistence_sqlite::test_fixtures::metadata::set_source_index_path(
        &case_conn,
        &ds.id,
        Some("../outside-index"),
    )
    .unwrap();
    let escaped = registered_source_index_dir(&case_conn, tmp.path(), &ds.id).unwrap_err();
    assert!(escaped.to_string().contains("escapes the case directory"));

    persistence_sqlite::test_fixtures::metadata::set_source_index_path(
        &case_conn,
        &ds.id,
        Some("search/custom-index"),
    )
    .unwrap();
    assert_eq!(
        registered_source_index_dir(&case_conn, tmp.path(), &ds.id).unwrap(),
        tmp.path().join("search/custom-index")
    );
}

#[test]
fn open_registered_source_db_rejects_missing_source_db() {
    let tmp = tempfile::TempDir::new().unwrap();
    let case_conn = case_connection();
    persistence_sqlite::test_fixtures::insert_case(&case_conn, "case-1", "Case").unwrap();
    let ds = domain::DataSource {
        id: DataSourceId("ds-missing".to_string()),
        name: "Missing Source".to_string(),
        kind: domain::DataSourceKind::Raw,
        source_path: std::path::PathBuf::from("D:/missing.raw"),
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    DataSourceRepo::new(&case_conn)
        .insert_with_storage(
            &domain::CaseId("case-1".to_string()),
            &ds,
            &persistence_source::control::source_storage(&ds.id.0, Some("linux"), None),
        )
        .unwrap();

    let err = open_registered_source_db(&case_conn, tmp.path(), &ds.id).unwrap_err();

    assert!(err.to_string().contains("source DB is missing"));
}

#[test]
fn open_registered_source_db_rejects_schema_version_mismatch() {
    let tmp = tempfile::TempDir::new().unwrap();
    let case_conn = case_connection();
    persistence_sqlite::test_fixtures::insert_case(&case_conn, "case-1", "Case").unwrap();
    let ds = domain::DataSource {
        id: DataSourceId("ds-old-schema".to_string()),
        name: "Old schema".to_string(),
        kind: domain::DataSourceKind::Raw,
        source_path: std::path::PathBuf::from("D:/old.raw"),
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(&ds.id.0, Some("linux"), None);
    storage.schema_version = Some("source_000_legacy".to_string());
    DataSourceRepo::new(&case_conn)
        .insert_with_storage(&domain::CaseId("case-1".to_string()), &ds, &storage)
        .unwrap();
    open_source_db(tmp.path(), &ds.id).unwrap();

    let error = open_registered_source_db(&case_conn, tmp.path(), &ds.id)
        .expect_err("obsolete source schema must be rejected");
    assert!(error.to_string().contains("re-import is required"));
}

#[test]
fn reconstruction_route_accepts_ready_metadata_but_ready_route_does_not() {
    let tmp = tempfile::TempDir::new().unwrap();
    let case_conn = case_connection();
    persistence_sqlite::test_fixtures::insert_case(&case_conn, "case-1", "Case").unwrap();
    let case_id = domain::CaseId("case-1".to_string());
    let ds = domain::DataSource {
        id: DataSourceId("ds-metadata".to_string()),
        name: "Metadata source".to_string(),
        kind: domain::DataSourceKind::E01,
        source_path: std::path::PathBuf::from("D:/metadata.E01"),
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(&ds.id.0, Some("linux"), None);
    storage.import_state = "ready_metadata".to_string();
    DataSourceRepo::new(&case_conn)
        .insert_with_storage(&case_id, &ds, &storage)
        .unwrap();
    open_source_db(tmp.path(), &ds.id).unwrap();

    let reconstruction =
        open_reconstruction_source_by_id(&case_conn, tmp.path(), &case_id, &ds.id).unwrap();
    assert_eq!(reconstruction.data_source_id, ds.id);
    assert_eq!(reconstruction.platform, domain::DataSourcePlatform::Linux);
    assert!(matches!(
        open_ready_source_by_id(&case_conn, tmp.path(), &case_id, &ds.id),
        Err(ReadySourceError::NotReady { .. })
    ));
}

#[test]
fn checkpoint_source_db_requires_wal_convergence() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("source.db");
    let writer = SourceWriteSession::open_at_path(&path, "checkpoint").unwrap();
    SourceMetaRepo::new(&writer)
        .write("payload", "first")
        .unwrap();

    checkpoint_source_db(&writer).unwrap();

    let (busy, log_frames, checkpointed_frames) =
        persistence_source::test_fixtures::passive_checkpoint(&writer).unwrap();
    assert_eq!(busy, 0);
    assert_eq!(log_frames, checkpointed_frames);
}

#[test]
fn checkpoint_source_db_fails_when_a_reader_pins_wal_frames() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("source.db");
    let writer = SourceWriteSession::open_at_path(&path, "checkpoint").unwrap();
    persistence_source::test_fixtures::disable_busy_wait(&writer).unwrap();
    SourceMetaRepo::new(&writer)
        .write("payload", "first")
        .unwrap();

    let mut reader = SourceReadSession::open_at_path(&path).unwrap();
    reader.begin_snapshot().unwrap();
    assert_eq!(
        SourceMetaRepo::new(&reader)
            .read("payload")
            .unwrap()
            .as_deref(),
        Some("first")
    );
    SourceMetaRepo::new(&writer)
        .write("payload", "second")
        .unwrap();

    let error = checkpoint_source_db(&writer).unwrap_err();
    assert!(error.to_string().contains("did not converge"));
    drop(reader);
}

#[test]
fn source_build_database_is_hidden_until_atomic_publish() {
    let tmp = tempfile::TempDir::new().unwrap();
    let data_source_id = DataSourceId("derived-build".to_string());
    let attempt_id = "11111111-1111-4111-8111-111111111111";
    let build_path = source_build_db_path(tmp.path(), &data_source_id, attempt_id).unwrap();
    let final_path = source_db_path(tmp.path(), &data_source_id);
    let connection = open_fresh_source_build_db(tmp.path(), &data_source_id, attempt_id).unwrap();
    let policy = persistence_source::test_fixtures::connection_policy(&connection).unwrap();
    assert_eq!(
        u32::try_from(policy.wal_autocheckpoint).unwrap(),
        SOURCE_BUILD_WAL_AUTOCHECKPOINT_PAGES
    );
    SourceMetaRepo::new(&connection)
        .write("catalogState", "complete")
        .unwrap();

    assert!(build_path.is_file());
    assert!(!final_path.exists());
    finalize_source_build_db(&connection).unwrap();
    drop(connection);
    let published = publish_source_build_db(tmp.path(), &data_source_id, attempt_id).unwrap();

    assert_eq!(published, final_path);
    assert!(final_path.is_file());
    assert!(!build_path.exists());
    let published_connection = SourceReadSession::open_at_path(&final_path).unwrap();
    assert_eq!(
        SourceMetaRepo::new(&published_connection)
            .read("catalogState")
            .unwrap()
            .as_deref(),
        Some("complete")
    );
}

#[test]
fn source_build_rejects_duplicate_attempt_without_overwriting_the_first_build() {
    let tmp = tempfile::TempDir::new().unwrap();
    let data_source_id = DataSourceId("derived-duplicate-attempt".to_string());
    let attempt_id = "77777777-7777-4777-8777-777777777777";
    let first = open_fresh_source_build_db(tmp.path(), &data_source_id, attempt_id).unwrap();
    SourceMetaRepo::new(&first)
        .write("sentinel", "keep")
        .unwrap();
    drop(first);

    let error = open_fresh_source_build_db(tmp.path(), &data_source_id, attempt_id)
        .expect_err("duplicate attempt must not replace its build database");

    assert!(error.to_string().contains("already has a build database"));
    let preserved = SourceReadSession::open_at_path(
        &source_build_db_path(tmp.path(), &data_source_id, attempt_id).unwrap(),
    )
    .unwrap();
    assert_eq!(
        SourceMetaRepo::new(&preserved)
            .read("sentinel")
            .unwrap()
            .as_deref(),
        Some("keep")
    );
}

#[test]
fn source_build_publish_rejects_an_unsealed_database() {
    let tmp = tempfile::TempDir::new().unwrap();
    let data_source_id = DataSourceId("derived-unsealed".to_string());
    let attempt_id = "88888888-8888-4888-8888-888888888888";
    let connection = open_fresh_source_build_db(tmp.path(), &data_source_id, attempt_id).unwrap();
    drop(connection);

    let error = publish_source_build_db(tmp.path(), &data_source_id, attempt_id)
        .expect_err("unsealed build must not publish");

    assert!(
        error.to_string().contains("not sealed"),
        "unexpected publish error: {error}"
    );
    assert!(!source_db_path(tmp.path(), &data_source_id).exists());
    assert!(
        source_build_db_path(tmp.path(), &data_source_id, attempt_id)
            .unwrap()
            .is_file()
    );
}

#[test]
fn fresh_source_build_refuses_to_replace_a_published_database() {
    let tmp = tempfile::TempDir::new().unwrap();
    let data_source_id = DataSourceId("derived-published".to_string());
    let published = open_source_db(tmp.path(), &data_source_id).unwrap();
    drop(published);

    let error = open_fresh_source_build_db(
        tmp.path(),
        &data_source_id,
        "22222222-2222-4222-8222-222222222222",
    )
    .unwrap_err();

    assert!(error.to_string().contains("already has a published"));
}

#[test]
fn controlled_discard_removes_unpublished_source_build_files() {
    let tmp = tempfile::TempDir::new().unwrap();
    let data_source_id = DataSourceId("derived-discard".to_string());
    let attempt_id = "33333333-3333-4333-8333-333333333333";
    let build_path = source_build_db_path(tmp.path(), &data_source_id, attempt_id).unwrap();
    let connection = open_fresh_source_build_db(tmp.path(), &data_source_id, attempt_id).unwrap();
    SourceMetaRepo::new(&connection)
        .write("catalogState", "partial")
        .unwrap();
    drop(connection);

    discard_source_build_db(tmp.path(), &data_source_id, attempt_id).unwrap();

    assert!(!build_path.exists());
    assert!(!PathBuf::from(format!("{}-wal", build_path.display())).exists());
    assert!(!PathBuf::from(format!("{}-shm", build_path.display())).exists());
}

#[test]
fn source_build_attempts_use_isolated_physical_paths() {
    let tmp = tempfile::TempDir::new().unwrap();
    let data_source_id = DataSourceId("derived-attempt-isolation".to_string());
    let first_attempt = "44444444-4444-4444-8444-444444444444";
    let second_attempt = "55555555-5555-4555-8555-555555555555";

    let first = open_fresh_source_build_db(tmp.path(), &data_source_id, first_attempt).unwrap();
    let second = open_fresh_source_build_db(tmp.path(), &data_source_id, second_attempt).unwrap();
    let first_path = source_build_db_path(tmp.path(), &data_source_id, first_attempt).unwrap();
    let second_path = source_build_db_path(tmp.path(), &data_source_id, second_attempt).unwrap();

    assert_ne!(first_path, second_path);
    assert!(first_path.is_file());
    assert!(second_path.is_file());
    drop(first);
    drop(second);
    discard_source_build_db(tmp.path(), &data_source_id, first_attempt).unwrap();
    assert!(!first_path.exists());
    assert!(second_path.exists());
}
