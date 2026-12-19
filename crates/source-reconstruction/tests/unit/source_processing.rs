use super::{fingerprint, PhaseClaim, ProcessingPhaseRunner};
use domain::DataSourceId;
use persistence_sqlite::repositories::DataSourceProcessingPhaseRepo;
use persistence_sqlite::repositories::ProcessingPhase;
use persistence_sqlite::repositories::ProcessingPhaseState;
use persistence_sqlite::CaseWriteSession;

const SOURCE_ID: &str = "derived-test-source";
const FINGERPRINT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn database(path: Option<&std::path::Path>) -> CaseWriteSession {
    let conn = match path {
        Some(path) => CaseWriteSession::open_or_create(path),
        None => CaseWriteSession::open_in_memory(),
    }
    .unwrap();
    conn.run_migrations().unwrap();
    persistence_sqlite::test_fixtures::insert_case(&conn, "case-1", "Native catalog").unwrap();
    persistence_sqlite::test_fixtures::insert_source(
        &conn,
        "case-1",
        SOURCE_ID,
        "VM disk",
        "ceph_rbd",
        "ceph-rbd://cluster/image",
    )
    .unwrap();
    conn
}

#[test]
fn catalog_completion_does_not_prequeue_dependent_phases() {
    let conn = database(None);
    let source = DataSourceId(SOURCE_ID.into());
    let runner = ProcessingPhaseRunner::new(&conn, &source, FINGERPRINT);
    let PhaseClaim::Acquired(attempt) = runner.claim_catalog().unwrap() else {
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
        runner.claim_catalog().unwrap(),
        PhaseClaim::Ready(_)
    ));
}

#[test]
fn failed_catalog_claim_retries_without_accepting_the_previous_owner() {
    let conn = database(None);
    let source = DataSourceId(SOURCE_ID.into());
    let runner = ProcessingPhaseRunner::new(&conn, &source, FINGERPRINT);
    let PhaseClaim::Acquired(first) = runner.claim_catalog().unwrap() else {
        panic!("catalog claim must be acquired");
    };
    runner
        .failed(&first, "catalog construction interrupted")
        .unwrap();
    let PhaseClaim::Acquired(second) = runner.claim_catalog().unwrap() else {
        panic!("failed catalog must admit a new attempt");
    };
    assert_ne!(first.attempt_id(), second.attempt_id());
    assert!(runner.ready(&first, "{}").is_err());
    runner.ready(&second, r#"{"recordCount":42}"#).unwrap();
    assert!(super::catalog_phase_is_current(&conn, &source, FINGERPRINT).unwrap());
}

#[test]
fn unrelated_source_schema_migration_does_not_invalidate_catalog_fingerprint() {
    let current = fingerprint::catalog_input_fingerprint(FINGERPRINT);
    let source_015 = source_kernel::storage::processing_phase_fingerprint(
        FINGERPRINT,
        ProcessingPhase::Catalog.as_str(),
        "source_015_ceph_bluestore_rbd_header_context",
        source_kernel::storage::CATALOG_POLICY_VERSION,
    );
    let latest = source_kernel::storage::processing_phase_fingerprint(
        FINGERPRINT,
        ProcessingPhase::Catalog.as_str(),
        persistence_source::control::latest_source_schema_version(),
        source_kernel::storage::CATALOG_POLICY_VERSION,
    );
    assert_eq!(current, source_015);
    assert_ne!(current, latest);
}

#[test]
fn catalog_policy_change_invalidates_catalog_fingerprint() {
    let current = fingerprint::catalog_input_fingerprint(FINGERPRINT);
    let changed = source_kernel::storage::processing_phase_fingerprint(
        FINGERPRINT,
        ProcessingPhase::Catalog.as_str(),
        source_kernel::storage::CATALOG_SCHEMA_DEPENDENCY,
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
    let PhaseClaim::Acquired(attempt) = runner.claim_catalog().unwrap() else {
        panic!("real catalog claim must be acquired");
    };
    persistence_sqlite::test_fixtures::expire_processing_phase_lease(
        &conn,
        &source,
        ProcessingPhase::Catalog,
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
