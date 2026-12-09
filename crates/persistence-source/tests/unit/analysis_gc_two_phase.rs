use super::*;
use crate::{
    control,
    fjall::{
        clone_verified_generation_with_control, seal_source_generation_with_control,
        DatabaseConfig, SourceStore,
    },
};
use domain::DataSourceId;
use std::{path::Path, sync::atomic::AtomicBool};

fn fixture() -> (tempfile::TempDir, std::path::PathBuf, SourceStore) {
    let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/analysis-gc");
    std::fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::tempdir_in(scratch).unwrap();
    let case = root.path().join("case");
    std::fs::create_dir_all(&case).unwrap();
    let connection = persistence_sqlite::open_or_create(&case.join("app.db")).unwrap();
    persistence_sqlite::runner::run_all(&connection).unwrap();
    connection
        .execute("INSERT INTO cases(id,name) VALUES('case','GC source')", [])
        .unwrap();
    connection
        .execute(
            "INSERT INTO data_sources(id,case_id,name,kind,source_path)
             VALUES('source','case','Source','raw','evidence.raw')",
            [],
        )
        .unwrap();
    let source_connection = control::open_source_db(&case, &DataSourceId("source".into())).unwrap();
    let source = crate::runtime::open_store_for_write(&source_connection)
        .unwrap()
        .unwrap();
    let receipt = source
        .write_raw(
            crate::fjall::KeyspaceName::Meta,
            b"fixture".to_vec(),
            b"gc".to_vec(),
            crate::fjall::PersistMode::SyncAll,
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

fn retired_generation(source: &SourceStore) -> std::path::PathBuf {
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
fn quarantine_releases_the_source_lock_before_deletion() {
    let (_root, case, source) = fixture();
    let directory = source.database().path().parent().unwrap();
    let retired = retired_generation(&source);
    let (outcome, quarantined) = quarantine_analysis_generations(directory)
        .unwrap()
        .expect("idle source admits reclamation");
    assert_eq!(outcome.removed, 0);
    assert_eq!(quarantined.len(), 1);
    assert!(!retired.exists());
    assert!(control::opening::open_source_database_read_only(
        &case.join("sources/source/source.db")
    )
    .is_ok());
    assert!(try_begin_generation_gc(directory).unwrap().is_some());
    for generation in quarantined {
        generation.remove().unwrap();
    }
    assert!(!has_pending_analysis_gc(directory).unwrap());
}
