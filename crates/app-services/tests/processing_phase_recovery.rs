use domain::DataSourceId;
use persistence_sqlite::repositories::DataSourceProcessingPhaseRepo;
use persistence_sqlite::repositories::ProcessingPhase;
use persistence_sqlite::repositories::ProcessingPhaseClaim;
use persistence_sqlite::repositories::ProcessingPhaseState;
use source_kernel::storage::recover_interrupted_processing_phases;

const FINGERPRINT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[test]
fn case_recovery_fails_expired_running_processing_phases() {
    let connection =
        persistence_sqlite::CaseWriteSession::open_in_memory().expect("open case database");
    connection.run_migrations().expect("run migrations");
    let now = chrono::Utc::now();
    let case = domain::CaseMeta {
        id: domain::CaseId("case-1".into()),
        name: "Recovery".into(),
        number: None,
        examiner: None,
        notes: None,
        created_at: now,
        updated_at: now,
    };
    persistence_sqlite::repositories::CaseRepo::new(&connection)
        .create(&case)
        .unwrap();
    let source = domain::DataSource {
        id: DataSourceId("rbd-source".into()),
        name: "VM disk".into(),
        kind: domain::DataSourceKind::CephRbd,
        source_path: "ceph-rbd://cluster/vm".into(),
        imported_at: now,
        provenance: domain::DataSourceProvenance::unknown(),
    };
    let storage = persistence_source::control::source_storage("rbd-source", Some("linux"), None);
    persistence_sqlite::repositories::DataSourceRepo::new(&connection)
        .insert_with_storage(&case.id, &source, &storage)
        .unwrap();

    let source_id = DataSourceId("rbd-source".to_string());
    let repository = DataSourceProcessingPhaseRepo::new(&connection);
    let claim = repository
        .claim(
            &source_id,
            ProcessingPhase::Artifacts,
            1,
            FINGERPRINT,
            "previous-process",
        )
        .expect("claim artifacts phase");
    assert!(matches!(claim, ProcessingPhaseClaim::Acquired(_)));
    persistence_sqlite::test_fixtures::structure_expire_processing_phase_lease(
        &connection,
        &source_id,
        ProcessingPhase::Artifacts,
    )
    .expect("expire abandoned processing lease");

    assert_eq!(
        recover_interrupted_processing_phases(&connection).expect("recover phases"),
        1
    );
    let recovered = repository
        .find(&source_id, ProcessingPhase::Artifacts)
        .expect("query phase")
        .expect("phase exists");
    assert_eq!(recovered.state, ProcessingPhaseState::Failed);
    assert_eq!(
        recovered.last_error.as_deref(),
        Some("Interrupted: application exited unexpectedly")
    );
}
