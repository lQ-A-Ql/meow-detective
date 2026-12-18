use domain::DataSourceId;
use persistence_sqlite::test_fixtures::{
    delete_processing_phase_source, insert_case, insert_default_processing_phase,
    insert_invalid_processing_phase, insert_source, processing_phase_columns,
    processing_phase_row_count, processing_phase_state_index_exists,
    structure_expire_processing_phase_lease as expire_processing_phase_lease,
    InvalidProcessingPhase,
};
use persistence_sqlite::{
    repositories::{
        DataSourceProcessingPhaseRepo, ProcessingPhase, ProcessingPhaseClaim,
        ProcessingPhaseCompletion, ProcessingPhaseState, ProcessingPhaseTransition,
    },
    runner, CaseWriteSession,
};

const DERIVED_SOURCE_ID: &str = "derived-vm-100";
const ORDINARY_SOURCE_ID: &str = "source-osd-0";
const OWNER_A: &str = "test-process-a";
const OWNER_B: &str = "test-process-b";

#[test]
fn phase_claim_admits_writer_before_reading_its_inputs() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("app.db");
    let mut claimant = CaseWriteSession::open_or_create(&path).unwrap();
    claimant.run_migrations().unwrap();
    insert_case(&claimant, "case-1", "PVE Case").unwrap();
    insert_source(
        &claimant,
        "case-1",
        DERIVED_SOURCE_ID,
        "derived",
        "ceph_rbd",
        "",
    )
    .unwrap();

    let other = CaseWriteSession::open_existing(&path).unwrap();
    persistence_sqlite::test_fixtures::set_submission_busy_timeout(
        &other,
        std::time::Duration::ZERO,
    )
    .unwrap();
    let (outcome_tx, outcome_rx) = std::sync::mpsc::channel();
    persistence_sqlite::test_fixtures::before_processing_phase_insert(&mut claimant, move || {
        let result = insert_source(&other, "case-1", ORDINARY_SOURCE_ID, "ordinary", "e01", "");
        outcome_tx.send(result).unwrap();
    })
    .unwrap();

    let outcome = DataSourceProcessingPhaseRepo::new(&claimant).claim(
        &DataSourceId(DERIVED_SOURCE_ID.into()),
        ProcessingPhase::Catalog,
        1,
        &fingerprint('a'),
        OWNER_A,
    );
    let competing = outcome_rx
        .try_recv()
        .expect("the race point must have been exercised");
    assert!(
        matches!(outcome, Ok(ProcessingPhaseClaim::Acquired(_))),
        "claim failed after its reads: {outcome:?}, competing write: {competing:?}"
    );
    assert!(competing.unwrap_err().is_busy());
}

fn fingerprint(byte: char) -> String {
    std::iter::repeat_n(byte, 64).collect()
}

fn setup_case_db() -> CaseWriteSession {
    let session = CaseWriteSession::open_in_memory().expect("open case database");
    session.run_migrations().expect("run case migrations");
    insert_case(&session, "case-1", "PVE Case").expect("insert case");
    for (source_id, kind) in [(DERIVED_SOURCE_ID, "ceph_rbd"), (ORDINARY_SOURCE_ID, "e01")] {
        insert_source(&session, "case-1", source_id, source_id, kind, "")
            .expect("insert data source");
    }
    session
}

fn acquire(
    repo: &DataSourceProcessingPhaseRepo<'_, persistence_sqlite::ReadWrite>,
    source_id: &DataSourceId,
    phase: ProcessingPhase,
    version: u32,
    input: &str,
    owner: &str,
) -> persistence_sqlite::repositories::DataSourceProcessingPhaseRecord {
    match repo
        .claim(source_id, phase, version, input, owner)
        .expect("claim processing phase")
    {
        ProcessingPhaseClaim::Acquired(record) => record,
        other => panic!("expected acquired phase, got {other:?}"),
    }
}

#[test]
fn migration_installs_constrained_phase_ledger_with_cascade_delete() {
    let conn = setup_case_db();
    assert_eq!(
        conn.current_schema_version().unwrap().as_deref(),
        Some(runner::latest_version())
    );

    let columns = processing_phase_columns(&conn).expect("query phase columns");
    assert_eq!(
        columns,
        [
            "data_source_id",
            "phase",
            "state",
            "version",
            "input_fingerprint",
            "owner_id",
            "attempt_id",
            "stats_json",
            "last_error",
            "started_at",
            "completed_at",
            "heartbeat_at",
            "lease_expires_at",
            "updated_at",
        ]
    );

    let source_id = DataSourceId(DERIVED_SOURCE_ID.into());
    for invalid in [
        InvalidProcessingPhase::UnknownPhase,
        InvalidProcessingPhase::UnknownState,
        InvalidProcessingPhase::ZeroVersion,
        InvalidProcessingPhase::InvalidFingerprint,
        InvalidProcessingPhase::ArrayStatistics,
    ] {
        assert!(insert_invalid_processing_phase(&conn, &source_id, invalid).is_err());
    }

    insert_default_processing_phase(&conn, &source_id, &fingerprint('a'))
        .expect("insert valid phase");
    assert!(processing_phase_state_index_exists(&conn).expect("query phase index"));
    delete_processing_phase_source(&conn, &source_id).expect("delete derived source");
    let remaining = processing_phase_row_count(&conn).expect("count processing phases");
    assert_eq!(remaining, 0);
}

#[test]
fn repository_claims_finishes_and_lists_in_catalog_order() {
    let conn = setup_case_db();
    let repo = DataSourceProcessingPhaseRepo::new(&conn);
    let source_id = DataSourceId(DERIVED_SOURCE_ID.to_string());
    let input = fingerprint('b');

    for phase in [
        ProcessingPhase::Search,
        ProcessingPhase::Platform,
        ProcessingPhase::Catalog,
    ] {
        let pending = repo
            .upsert(&source_id, phase, 1, &input)
            .expect("upsert phase");
        assert_eq!(pending.state, ProcessingPhaseState::Pending);
    }

    let running = acquire(
        &repo,
        &source_id,
        ProcessingPhase::Catalog,
        1,
        &input,
        OWNER_A,
    );
    assert_eq!(running.state, ProcessingPhaseState::Running);
    assert_eq!(running.owner_id.as_deref(), Some(OWNER_A));
    assert!(running.attempt_id.is_some());
    assert!(running.lease_expires_at.is_some());

    let ready = repo
        .finish(
            &source_id,
            ProcessingPhase::Catalog,
            ProcessingPhaseCompletion::new(
                1,
                &input,
                OWNER_A,
                running.attempt_id.as_deref().expect("attempt ID"),
                ProcessingPhaseTransition::ready(r#"{"files":42}"#),
            ),
        )
        .expect("complete catalog");
    assert_eq!(ready.state, ProcessingPhaseState::Ready);
    assert!(ready.completed_at.is_some());
    assert!(ready.lease_expires_at.is_none());

    let listed = repo.list_for_data_source(&source_id).expect("list phases");
    assert_eq!(
        listed.iter().map(|record| record.phase).collect::<Vec<_>>(),
        [
            ProcessingPhase::Catalog,
            ProcessingPhase::Platform,
            ProcessingPhase::Search,
        ]
    );
    assert_eq!(
        repo.claim(&source_id, ProcessingPhase::Catalog, 1, &input, OWNER_A)
            .expect("claim ready phase"),
        ProcessingPhaseClaim::Ready(ready)
    );
}

#[test]
fn claim_is_single_owner_and_reclaims_only_after_lease_expiry() {
    let conn = setup_case_db();
    let repo = DataSourceProcessingPhaseRepo::new(&conn);
    let source_id = DataSourceId(DERIVED_SOURCE_ID.to_string());
    let input = fingerprint('c');
    let first = acquire(
        &repo,
        &source_id,
        ProcessingPhase::Graph,
        1,
        &input,
        OWNER_A,
    );

    let busy = repo
        .claim(&source_id, ProcessingPhase::Graph, 1, &input, OWNER_A)
        .expect("repeat same-process claim");
    assert!(matches!(busy, ProcessingPhaseClaim::Busy(_)));

    let other_owner_busy = repo
        .claim(&source_id, ProcessingPhase::Graph, 1, &input, OWNER_B)
        .expect("different owner cannot steal an active lease");
    assert!(matches!(other_owner_busy, ProcessingPhaseClaim::Busy(_)));

    expire_processing_phase_lease(&conn, &source_id, ProcessingPhase::Graph)
        .expect("expire graph lease");

    let replacement = acquire(
        &repo,
        &source_id,
        ProcessingPhase::Graph,
        1,
        &input,
        OWNER_B,
    );
    assert_ne!(replacement.attempt_id, first.attempt_id);
    assert!(repo
        .finish(
            &source_id,
            ProcessingPhase::Graph,
            ProcessingPhaseCompletion::new(
                1,
                &input,
                OWNER_A,
                first.attempt_id.as_deref().expect("first attempt"),
                ProcessingPhaseTransition::ready("{}"),
            ),
        )
        .is_err());

    let heartbeat = repo
        .heartbeat(
            &source_id,
            ProcessingPhase::Graph,
            1,
            &input,
            OWNER_B,
            replacement
                .attempt_id
                .as_deref()
                .expect("replacement attempt"),
        )
        .expect("heartbeat replacement");
    assert_eq!(heartbeat.state, ProcessingPhaseState::Running);
}

#[test]
fn recovery_marks_interrupted_phases_failed_and_retryable() {
    let conn = setup_case_db();
    let repo = DataSourceProcessingPhaseRepo::new(&conn);
    let source_id = DataSourceId(DERIVED_SOURCE_ID.to_string());
    let input = fingerprint('6');
    let running = acquire(
        &repo,
        &source_id,
        ProcessingPhase::Search,
        1,
        &input,
        OWNER_A,
    );
    expire_processing_phase_lease(&conn, &source_id, ProcessingPhase::Search)
        .expect("expire interrupted phase lease");

    let recovered = repo
        .recover_interrupted("Interrupted: application exited unexpectedly")
        .expect("recover interrupted phase");
    assert_eq!(recovered, 1);

    let failed = repo
        .find(&source_id, ProcessingPhase::Search)
        .expect("query recovered phase")
        .expect("recovered phase exists");
    assert_eq!(failed.state, ProcessingPhaseState::Failed);
    assert_eq!(
        failed.last_error.as_deref(),
        Some("Interrupted: application exited unexpectedly")
    );
    assert!(failed.lease_expires_at.is_none());

    assert!(repo
        .finish(
            &source_id,
            ProcessingPhase::Search,
            ProcessingPhaseCompletion::new(
                1,
                &input,
                OWNER_A,
                running.attempt_id.as_deref().expect("interrupted attempt"),
                ProcessingPhaseTransition::ready("{}"),
            ),
        )
        .is_err());
    let retry = acquire(
        &repo,
        &source_id,
        ProcessingPhase::Search,
        1,
        &input,
        OWNER_B,
    );
    assert_ne!(retry.attempt_id, running.attempt_id);
}

#[test]
fn recovery_preserves_unexpired_running_phase() {
    let conn = setup_case_db();
    let repo = DataSourceProcessingPhaseRepo::new(&conn);
    let source_id = DataSourceId(DERIVED_SOURCE_ID.to_string());
    let input = fingerprint('7');
    acquire(
        &repo,
        &source_id,
        ProcessingPhase::Search,
        1,
        &input,
        OWNER_A,
    );

    let recovered = repo
        .recover_interrupted("Interrupted: application exited unexpectedly")
        .expect("recover interrupted phase");

    assert_eq!(recovered, 0);
    let running = repo
        .find(&source_id, ProcessingPhase::Search)
        .expect("query running phase")
        .expect("running phase exists");
    assert_eq!(running.state, ProcessingPhaseState::Running);
    assert!(running.lease_expires_at.is_some());
}

#[test]
fn failed_phase_retries_and_identity_change_resets_ready_work() {
    let conn = setup_case_db();
    let repo = DataSourceProcessingPhaseRepo::new(&conn);
    let source_id = DataSourceId(DERIVED_SOURCE_ID.to_string());
    let original = fingerprint('d');
    let changed = fingerprint('e');
    let first = acquire(
        &repo,
        &source_id,
        ProcessingPhase::Artifacts,
        1,
        &original,
        OWNER_A,
    );
    let failed = repo
        .finish(
            &source_id,
            ProcessingPhase::Artifacts,
            ProcessingPhaseCompletion::new(
                1,
                &original,
                OWNER_A,
                first.attempt_id.as_deref().expect("attempt"),
                ProcessingPhaseTransition::failed(r#"{"parsed":3}"#, "parser stopped"),
            ),
        )
        .expect("fail phase");
    assert_eq!(failed.state, ProcessingPhaseState::Failed);

    let retry = acquire(
        &repo,
        &source_id,
        ProcessingPhase::Artifacts,
        1,
        &original,
        OWNER_A,
    );
    let ready = repo
        .finish(
            &source_id,
            ProcessingPhase::Artifacts,
            ProcessingPhaseCompletion::new(
                1,
                &original,
                OWNER_A,
                retry.attempt_id.as_deref().expect("retry attempt"),
                ProcessingPhaseTransition::ready(r#"{"parsed":4}"#),
            ),
        )
        .expect("finish retry");
    assert_eq!(ready.state, ProcessingPhaseState::Ready);

    let reset = repo
        .upsert(&source_id, ProcessingPhase::Artifacts, 2, &changed)
        .expect("reset changed identity");
    assert_eq!(reset.state, ProcessingPhaseState::Pending);
    assert!(reset.owner_id.is_none());
    assert!(reset.attempt_id.is_none());
}

#[test]
fn active_phase_identity_cannot_be_replaced_before_lease_expiry() {
    let conn = setup_case_db();
    let repo = DataSourceProcessingPhaseRepo::new(&conn);
    let source_id = DataSourceId(DERIVED_SOURCE_ID.to_string());
    let original = fingerprint('1');
    let changed = fingerprint('2');
    acquire(
        &repo,
        &source_id,
        ProcessingPhase::Graph,
        1,
        &original,
        OWNER_A,
    );

    let error = repo
        .upsert(&source_id, ProcessingPhase::Graph, 2, &changed)
        .expect_err("active phase identity must remain fenced");

    assert!(error
        .to_string()
        .contains("identity cannot change while its lease is active"));
    let current = repo
        .find(&source_id, ProcessingPhase::Graph)
        .expect("query current phase")
        .expect("current phase exists");
    assert_eq!(current.state, ProcessingPhaseState::Running);
    assert_eq!(current.input_fingerprint, original);
}

#[test]
fn repository_rejects_invalid_sources_payloads_and_stale_attempts() {
    let conn = setup_case_db();
    let repo = DataSourceProcessingPhaseRepo::new(&conn);
    let source_id = DataSourceId(DERIVED_SOURCE_ID.to_string());
    let unknown_id = DataSourceId("missing-source".to_string());
    let input = fingerprint('f');

    assert!(repo
        .claim(&unknown_id, ProcessingPhase::Artifacts, 1, &input, OWNER_A)
        .is_err());
    assert!(repo
        .claim(&source_id, ProcessingPhase::Artifacts, 0, &input, OWNER_A)
        .is_err());
    assert!(repo
        .claim(
            &source_id,
            ProcessingPhase::Artifacts,
            1,
            &input.to_uppercase(),
            OWNER_A
        )
        .is_err());

    let running = acquire(
        &repo,
        &source_id,
        ProcessingPhase::Artifacts,
        1,
        &input,
        OWNER_A,
    );
    let attempt = running.attempt_id.as_deref().expect("attempt");
    assert!(repo
        .finish(
            &source_id,
            ProcessingPhase::Artifacts,
            ProcessingPhaseCompletion::new(
                1,
                &input,
                OWNER_A,
                attempt,
                ProcessingPhaseTransition {
                    state: ProcessingPhaseState::Failed,
                    stats_json: "{}",
                    last_error: None,
                },
            ),
        )
        .is_err());
    assert!(repo
        .finish(
            &source_id,
            ProcessingPhase::Artifacts,
            ProcessingPhaseCompletion::new(
                1,
                &input,
                OWNER_A,
                "wrong-attempt",
                ProcessingPhaseTransition::ready("{}"),
            ),
        )
        .is_err());
    assert!(repo
        .heartbeat(
            &source_id,
            ProcessingPhase::Artifacts,
            1,
            &input,
            OWNER_B,
            attempt,
        )
        .is_err());
}
