use super::{fingerprint, PhaseClaim, ProcessingPhaseRunner};
use domain::DataSourceId;
use persistence_sqlite::repositories::processing_phase_repo::{
    DataSourceProcessingPhaseRepo, ProcessingPhase, ProcessingPhaseState,
};

const SOURCE_ID: &str = "derived-test-source";
const FINGERPRINT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn database(path: Option<&std::path::Path>) -> rusqlite::Connection {
    let conn = match path {
        Some(path) => persistence_sqlite::open_or_create(path),
        None => persistence_sqlite::open_in_memory(),
    }
    .unwrap();
    persistence_sqlite::runner::run_all(&conn).unwrap();
    conn.execute(
        "INSERT INTO cases(id,name) VALUES('case-1','Native catalog')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO data_sources(id,case_id,name,kind,source_path)
         VALUES(?1,'case-1','VM disk','ceph_rbd','ceph-rbd://cluster/image')",
        [SOURCE_ID],
    )
    .unwrap();
    conn
}

#[test]
fn catalog_completion_does_not_prequeue_dependent_phases() {
    let conn = database(None);
    let source = DataSourceId(SOURCE_ID.into());
    let runner = ProcessingPhaseRunner::new(&conn, &source, FINGERPRINT);
    let PhaseClaim::Acquired(attempt) = runner.claim(ProcessingPhase::Catalog).unwrap() else {
        panic!("real catalog claim must be acquired");
    };
    runner.ready(&attempt, r#"{"recordCount":42}"#).unwrap();
    let phases = DataSourceProcessingPhaseRepo::new(&conn)
        .list_for_data_source(&source)
        .unwrap();
    assert_eq!(phases.len(), 1);
    assert_eq!(phases[0].phase, ProcessingPhase::Catalog);
    assert_eq!(phases[0].state, ProcessingPhaseState::Ready);
    assert!(super::catalog_phase_is_current(&conn, &source, FINGERPRINT).unwrap());
    assert!(matches!(
        runner.claim(ProcessingPhase::Catalog).unwrap(),
        PhaseClaim::Ready(_)
    ));
}

#[test]
fn failed_catalog_claim_retries_without_accepting_the_previous_owner() {
    let conn = database(None);
    let source = DataSourceId(SOURCE_ID.into());
    let runner = ProcessingPhaseRunner::new(&conn, &source, FINGERPRINT);
    let PhaseClaim::Acquired(first) = runner.claim(ProcessingPhase::Catalog).unwrap() else {
        panic!("catalog claim must be acquired");
    };
    runner
        .failed(&first, "catalog construction interrupted")
        .unwrap();
    let PhaseClaim::Acquired(second) = runner.claim(ProcessingPhase::Catalog).unwrap() else {
        panic!("failed catalog must admit a new attempt");
    };
    assert_ne!(first.attempt_id(), second.attempt_id());
    assert!(runner.ready(&first, "{}").is_err());
    runner.ready(&second, r#"{"recordCount":42}"#).unwrap();
    assert!(super::catalog_phase_is_current(&conn, &source, FINGERPRINT).unwrap());
}

#[test]
fn unrelated_source_schema_migration_does_not_invalidate_catalog_fingerprint() {
    let current = fingerprint::phase_input_fingerprint(FINGERPRINT, ProcessingPhase::Catalog);
    let source_015 = fingerprint::phase_input_fingerprint_with_contract(
        FINGERPRINT,
        ProcessingPhase::Catalog,
        "source_015_ceph_bluestore_rbd_header_context",
        source_kernel::derived_source_catalog::CATALOG_POLICY_VERSION,
    );
    let latest = fingerprint::phase_input_fingerprint_with_contract(
        FINGERPRINT,
        ProcessingPhase::Catalog,
        persistence_sqlite::runner::latest_source_version(),
        source_kernel::derived_source_catalog::CATALOG_POLICY_VERSION,
    );
    assert_eq!(current, source_015);
    assert_ne!(current, latest);
}

#[test]
fn catalog_policy_change_invalidates_catalog_fingerprint() {
    let current = fingerprint::phase_input_fingerprint(FINGERPRINT, ProcessingPhase::Catalog);
    let changed = fingerprint::phase_input_fingerprint_with_contract(
        FINGERPRINT,
        ProcessingPhase::Catalog,
        fingerprint::phase_schema_dependency(ProcessingPhase::Catalog),
        "rbd-filesystem-catalog-v3",
    );
    assert_ne!(current, changed);
}

#[test]
fn processing_phase_heartbeat_refreshes_a_file_backed_lease() {
    let parent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/catalog-heartbeat");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let conn = database(Some(&root.path().join("app.db")));
    let source = DataSourceId(SOURCE_ID.into());
    let runner = ProcessingPhaseRunner::new(&conn, &source, FINGERPRINT);
    let PhaseClaim::Acquired(attempt) = runner.claim(ProcessingPhase::Catalog).unwrap() else {
        panic!("real catalog claim must be acquired");
    };
    conn.execute(
        "UPDATE data_source_processing_phases
         SET heartbeat_at='2000-01-01 00:00:00',lease_expires_at='2000-01-01 00:00:01'
         WHERE data_source_id=?1 AND phase='catalog'",
        [&source.0],
    )
    .unwrap();
    let heartbeat = runner
        .start_heartbeat_with_interval(&attempt, std::time::Duration::from_millis(10))
        .unwrap();
    let started = std::time::Instant::now();
    let saved = loop {
        let saved = DataSourceProcessingPhaseRepo::new(&conn)
            .find(&source, ProcessingPhase::Catalog)
            .unwrap()
            .unwrap();
        if saved.heartbeat_at.as_deref() != Some("2000-01-01 00:00:00") {
            break saved;
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        std::thread::yield_now();
    };
    drop(heartbeat);
    assert_ne!(
        saved.lease_expires_at.as_deref(),
        Some("2000-01-01 00:00:01")
    );
}
