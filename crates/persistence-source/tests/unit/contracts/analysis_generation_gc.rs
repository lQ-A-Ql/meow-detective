use crate::tests::sql_support::SqlTestAccess;
use crate::{
    control,
    publication::{
        drain_analysis_generation_gc, reclaim_analysis_generations, request_analysis_generation_gc,
    },
    store::{
        seal_source_generation_with_control,
        test_fixtures::{clone_verified_generation_with_control, DatabaseConfig},
        SourceStore,
    },
    SourceReadSession, SourceWriteSession,
};
use domain::DataSourceId;
use persistence_sqlite::CaseWriteSession;
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};

fn fixture() -> (tempfile::TempDir, PathBuf, SourceStore) {
    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../output/repair-2026-11-13/analysis/tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::tempdir_in(scratch).unwrap();
    let case = root.path().join("case");
    register_case(&case);
    let connection =
        SourceWriteSession::open_or_create(&case, &DataSourceId("source".into())).unwrap();
    let source = connection.open_store_for_write().unwrap().unwrap();
    let receipt = source
        .write_raw(
            crate::store::test_fixtures::KeyspaceName::Meta,
            b"fixture".to_vec(),
            b"gc".to_vec(),
            crate::store::PersistMode::SyncAll,
        )
        .unwrap();
    seal_source_generation_with_control(
        &source,
        "source",
        "original",
        &hex::encode(receipt.batch_digest),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    (root, case, (*source).clone())
}

fn register_case(root: &Path) {
    std::fs::create_dir_all(root).unwrap();
    let connection = CaseWriteSession::open_or_create(&root.join("app.db")).unwrap();
    connection.run_migrations().unwrap();
    persistence_sqlite::test_fixtures::insert_case(&connection, "case", "GC source").unwrap();
    persistence_sqlite::test_fixtures::insert_source(
        &connection,
        "case",
        "source",
        "Source",
        "raw",
        "evidence.raw",
    )
    .unwrap();
}

fn generation(source: &SourceStore) -> PathBuf {
    let attempt = format!("analysis-{}", uuid::Uuid::new_v4());
    let path = source
        .database()
        .path()
        .parent()
        .unwrap()
        .join(format!("source.fjall.build.{attempt}"));
    let (target, verified) = clone_verified_generation_with_control(
        source,
        &source.database().read_snapshot(),
        "source",
        &path,
        DatabaseConfig::default(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    verified
        .seal(&target, &attempt, &AtomicBool::new(false))
        .unwrap();
    path
}

#[test]
fn reclamation_is_bounded_and_preserves_unknown_directories() {
    let (_root, _case, source) = fixture();
    let directory = source.database().path().parent().unwrap();
    let paths = (0..10).map(|_| generation(&source)).collect::<Vec<_>>();
    let unknown = directory.join(format!(
        "source.fjall.build.analysis-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir(&unknown).unwrap();
    assert_eq!(
        reclaim_analysis_generations(directory)
            .unwrap()
            .unwrap()
            .removed,
        8
    );
    assert_eq!(
        reclaim_analysis_generations(directory)
            .unwrap()
            .unwrap()
            .removed,
        2
    );
    assert!(paths.iter().all(|path| !path.exists()));
    assert!(unknown.is_dir());
    assert!(source.database().path().is_dir());
}

#[test]
fn an_old_sqlite_transaction_blocks_gc_before_its_first_generation_resolution() {
    let (_root, case, source) = fixture();
    let source_id = DataSourceId("source".into());
    let old = generation(&source);
    let new = generation(&source);
    let binding = SourceWriteSession::open_or_create(&case, &source_id).unwrap();
    control::generation::bind_generation(&binding, old.file_name().unwrap().to_str().unwrap())
        .unwrap();
    drop(binding);
    let mut reader =
        SourceReadSession::open_at_path(&control::source_db_path(&case, &source_id)).unwrap();
    reader
        .with_read_snapshot(|transaction| {
            let observed: String = transaction
                .query_row(
                    "SELECT value FROM source_meta WHERE key='fjall_root'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            let writer = SourceWriteSession::open_or_create(&case, &source_id).unwrap();
            control::generation::bind_generation(
                &writer,
                new.file_name().unwrap().to_str().unwrap(),
            )
            .unwrap();
            drop(writer);
            assert!(
                reclaim_analysis_generations(source.database().path().parent().unwrap())
                    .unwrap()
                    .is_none()
            );
            let retained: String = transaction
                .query_row(
                    "SELECT value FROM source_meta WHERE key='fjall_root'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(observed, retained);
            assert!(old.is_dir());
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
    drop(reader);
    assert_eq!(
        reclaim_analysis_generations(source.database().path().parent().unwrap())
            .unwrap()
            .unwrap()
            .removed,
        1
    );
    assert!(!old.exists());
    assert!(new.is_dir());
}

#[test]
fn first_analysis_has_no_retired_generation_to_wait_for() {
    let (_root, case, source) = fixture();
    let current = generation(&source);
    let connection =
        SourceWriteSession::open_or_create(&case, &DataSourceId("source".into())).unwrap();
    control::generation::bind_generation(
        &connection,
        current.file_name().unwrap().to_str().unwrap(),
    )
    .unwrap();
    request_analysis_generation_gc(current.parent().unwrap()).unwrap();
    drain_analysis_generation_gc(Duration::ZERO).unwrap();
    assert!(current.is_dir());
    assert!(source.database().path().is_dir());
}

#[test]
fn queued_gc_completes_after_last_sql_and_fjall_references_close() {
    let (_root, case, source) = fixture();
    let directory = source.database().path().parent().unwrap();
    let old = generation(&source);
    let held = crate::runtime::ReadWriteStorageRuntime::open(&old)
        .unwrap()
        .source();
    let connection =
        SourceWriteSession::open_or_create(&case, &DataSourceId("source".into())).unwrap();
    request_analysis_generation_gc(directory).unwrap();
    assert!(old.is_dir());
    drop(connection);
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        old.is_dir(),
        "live Fjall reference must retain the generation"
    );
    drop(held);
    drain_analysis_generation_gc(Duration::from_secs(5)).unwrap();
    assert!(!old.exists());
    assert!(source.database().path().is_dir());
}

#[test]
fn a_new_process_can_reclaim_generations_without_a_previous_memory_queue() {
    let (_root, _case, source) = fixture();
    let old = generation(&source);
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "tests::analysis_generation_gc::gc_after_restart_child",
            "--nocapture",
        ])
        .env(
            "FORENSICS_GC_RESTART_SOURCE",
            source.database().path().parent().unwrap(),
        )
        .status()
        .unwrap();
    assert!(status.success());
    assert!(!old.exists());
    assert!(source.database().path().is_dir());
}

#[test]
fn reclamation_keeps_the_catalog_generation_referenced_by_the_current_results() {
    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-workspaces/gc-catalog");
    std::fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::tempdir_in(scratch).unwrap();
    register_case(root.path());
    let source_id = DataSourceId("source".into());
    let connection = SourceWriteSession::open_or_create(root.path(), &source_id).unwrap();
    let base_name = format!("source.fjall.build.analysis-{}", uuid::Uuid::new_v4());
    control::generation::bind_generation(&connection, &base_name).unwrap();
    let base = connection.open_store_for_write().unwrap().unwrap();
    seal_source_generation_with_control(
        &base,
        "source",
        &base_name,
        &"a".repeat(64),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let old = generation(&base);
    let current = generation(&base);
    control::generation::bind_generation(
        &connection,
        current.file_name().unwrap().to_str().unwrap(),
    )
    .unwrap();
    let base_path = base.database().path().to_owned();
    let directory = base_path.parent().unwrap().to_owned();
    drop(base);
    drop(connection);
    let outcome = reclaim_analysis_generations(&directory).unwrap().unwrap();
    assert_eq!(outcome.removed, 1);
    assert!(!old.exists());
    assert!(base_path.is_dir());
    assert!(current.is_dir());
    let reopened = crate::runtime::ReadOnlyStorageRuntime::open(current)
        .unwrap()
        .source();
    crate::store::verify_source_generation_with_control(
        reopened.source_store(),
        "source",
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
}

#[test]
#[ignore = "requires FORENSICS_GC_RESTART_SOURCE from the parent regression test"]
fn gc_after_restart_child() {
    let directory = PathBuf::from(
        std::env::var_os("FORENSICS_GC_RESTART_SOURCE")
            .expect("parent test supplies source directory"),
    );
    request_analysis_generation_gc(&directory).unwrap();
    drain_analysis_generation_gc(Duration::from_secs(5)).unwrap();
}
