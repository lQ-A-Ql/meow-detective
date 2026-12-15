use chrono::Utc;
use domain::{CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_source::control::connections::try_begin_generation_gc;
use persistence_source::control::opening::latest_source_schema_version;
use persistence_source::control::paths::source_dir;
use persistence_source::{SourceReadSession, SourceWriteSession};
use persistence_sqlite::repositories::case_repo::CaseRepo;
use persistence_sqlite::repositories::datasource_repo::{DataSourceRepo, DataSourceStorage};
use persistence_sqlite::{CaseReadSession, CaseWriteSession, DbError};
use std::path::PathBuf;

fn setup_registered_source(source_id: &str) -> (tempfile::TempDir, PathBuf, DataSourceId, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let case_root = dir.path().join("case");
    std::fs::create_dir_all(&case_root).unwrap();
    let case_db = case_root.join("app.db");
    let source = DataSourceId(source_id.to_string());

    let mut case_writer = CaseWriteSession::open_or_create(&case_db).unwrap();
    case_writer.run_migrations().unwrap();
    let meta = CaseMeta {
        id: CaseId("case-1".to_string()),
        name: "Source session case".to_string(),
        number: None,
        examiner: None,
        notes: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    let ds = DataSource {
        id: source.clone(),
        name: "evidence".to_string(),
        kind: DataSourceKind::Raw,
        source_path: dir.path().join("evidence.raw"),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = DataSourceStorage::source_db(&source.0, Some("windows"), None);
    storage.import_state = "ready".to_string();
    case_writer
        .with_immediate_tx(|tx| {
            CaseRepo::create_in(tx, &meta)?;
            DataSourceRepo::insert_with_storage_in(tx, &meta.id, &ds, &storage)
        })
        .unwrap();

    (dir, case_root, source, case_db)
}

#[test]
fn write_session_configures_source_fjall_checks_integrity_and_scoping() {
    let (_dir, case_root, source_id, _case_db) = setup_registered_source("source-open");
    let mut writer = SourceWriteSession::open_or_create(&case_root, &source_id).unwrap();

    assert_eq!(writer.source_id().unwrap().as_deref(), Some("source-open"));
    assert_eq!(writer.generation_name().unwrap(), "source.fjall");
    assert_eq!(
        writer.schema_version().unwrap().as_deref(),
        Some(latest_source_schema_version())
    );
    assert!(writer
        .bound_generation_root(&source_id)
        .unwrap()
        .ends_with("source.fjall"));
    assert!(writer.open_store_for_write().unwrap().is_some());
    assert!(writer.open_store().unwrap().is_some());
    writer.require_store().unwrap();
    writer.checkpoint_wal().unwrap();
    writer.verify_integrity().unwrap();
    assert!(!writer.in_transaction());

    let gen2_dir = source_dir(&case_root, &source_id).join("source.fjall.build.gen-2");
    std::fs::create_dir_all(&gen2_dir).unwrap();
    let err = writer
        .with_immediate_tx::<(), DbError>(|tx| {
            tx.bind_generation("source.fjall.build.gen-rollback")?;
            assert_eq!(tx.generation_name()?, "source.fjall.build.gen-rollback");
            Err(DbError::System("abort generation bind".into()))
        })
        .unwrap_err();
    assert!(matches!(err, DbError::System(_)));
    assert!(!writer.in_transaction());
    assert_eq!(writer.generation_name().unwrap(), "source.fjall");

    writer
        .with_immediate_tx(|tx| {
            tx.bind_generation_if_current("source.fjall", "source.fjall.build.gen-2")
        })
        .unwrap();
    assert_eq!(
        writer.generation_name().unwrap(),
        "source.fjall.build.gen-2"
    );
}

#[test]
fn read_session_opens_registered_source_isolates_snapshot_and_pins_gc() {
    let (_dir, case_root, source_id, case_db) = setup_registered_source("source-pin");
    let dir_path = source_dir(&case_root, &source_id);

    let writer = SourceWriteSession::open_or_create(&case_root, &source_id).unwrap();
    let _initial_store = writer.open_store_for_write().unwrap().unwrap();
    drop(_initial_store);
    // Drop writer so only the reader pin below blocks GC later.
    drop(writer);

    let case_reader = CaseReadSession::open(&case_db).unwrap();
    let mut reader =
        SourceReadSession::open_registered(&case_reader, &case_root, &source_id).unwrap();
    assert_eq!(reader.source_id().unwrap().as_deref(), Some("source-pin"));
    assert_eq!(reader.generation_name().unwrap(), "source.fjall");
    reader.require_store().unwrap();
    reader.verify_integrity().unwrap();

    // Open reader holds a tracked ConnectionPin so generation GC sees an active reader.
    assert!(try_begin_generation_gc(&dir_path).unwrap().is_none());

    let mut writer =
        SourceWriteSession::open_registered(&case_reader, &case_root, &source_id).unwrap();
    reader
        .with_read_snapshot(|snapshot| -> persistence_sqlite::DbResult<()> {
            assert_eq!(snapshot.source_id()?.as_deref(), Some("source-pin"));
            assert_eq!(snapshot.generation_name()?, "source.fjall");

            writer.with_immediate_tx(|tx| {
                tx.bind_generation_if_current("source.fjall", "source.fjall.build.gen-2")
            })?;

            assert_eq!(snapshot.generation_name()?, "source.fjall");
            Ok(())
        })
        .unwrap();

    assert_eq!(
        reader.generation_name().unwrap(),
        "source.fjall.build.gen-2"
    );
    drop(writer);
    drop(reader);

    let gc_guard = try_begin_generation_gc(&dir_path).unwrap();
    assert!(gc_guard.is_some());
}

#[test]
fn read_store_and_snapshot_keep_generation_alive_after_control_session_closes() {
    let (_dir, root, source, _case_db) = setup_registered_source("source-read-pin");
    let writer = SourceWriteSession::open_or_create(&root, &source).unwrap();
    let store = writer.open_store_for_write().unwrap().unwrap();
    let path = store.database().path().to_path_buf();
    drop(store);
    drop(writer);

    let reader =
        SourceReadSession::open_at_path(&source_dir(&root, &source).join("source.db")).unwrap();
    let handle = reader.require_store().unwrap();
    let snapshot = handle.read_snapshot();
    assert_eq!(handle.path(), path);
    drop(reader);
    assert!(
        persistence_source::runtime::close_source_store_at_path(&path)
            .unwrap()
            .is_none()
    );
    drop(handle);
    assert!(
        persistence_source::runtime::close_source_store_at_path(&path)
            .unwrap()
            .is_none()
    );
    drop(snapshot);
    assert!(
        persistence_source::runtime::close_source_store_at_path(&path)
            .unwrap()
            .is_some()
    );
}
