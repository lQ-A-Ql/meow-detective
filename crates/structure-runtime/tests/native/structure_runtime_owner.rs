use crate::{fixture, runs};

use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

use domain::structure::{
    ActivityState, RunKey, RunOwner, RunState, StructureRequest, StructureSubmission, TargetStatus,
};
use persistence_sqlite::repositories::RunEvent;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::RunRepoError;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureReceiptScope;
use persistence_sqlite::repositories::StructureRunRepo;
use sha2::{Digest, Sha256};
use structure_runtime::structure_runtime::{
    registered_registry, registered_source_seed, run, source_scope_id, RuntimeError, RuntimeReport,
    RuntimeStart,
};

use fixture::Fixture;

fn execute(
    fixture: &mut Fixture,
    request: &StructureRequest,
    owner: &RunOwner,
) -> Result<RuntimeReport, RuntimeError> {
    let scope = source_scope_id(request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request,
            registry: &registered_registry().unwrap(),
            owner,
            submission: &StructureSubmission::from_registered(request).unwrap(),
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        seeds,
        vec![],
    )
}

fn assert_no_activities(fixture: &Fixture, owner: &RunOwner) {
    assert!(StructureRunRepo::new(&fixture.connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .is_empty());
    let counts: (u64, u64, u64) =
        persistence_sqlite::test_fixtures::runtime_rows(&fixture.connection)
            .map(|r| (r.activities, r.definitions, r.receipt_bodies))
            .unwrap();
    assert_eq!(counts, (0, 0, 0));
    assert!(!fixture.connection.in_transaction());
}

#[test]
fn missing_run_owner_rejects_real_raw_work_and_an_empty_execution() {
    let mut fixture = Fixture::new();
    let capture = fixture.source("unregistered", b"actual RAW content without a run owner");
    let request = fixture.request(vec![capture.clone()]);
    let owner = RunOwner {
        key: RunKey {
            case_id: request.case_id.clone(),
            run_id: "missing-run".into(),
        },
        attempt_id: "attempt".into(),
        owner_id: "owner".into(),
    };
    assert!(matches!(
        execute(&mut fixture, &request, &owner),
        Err(RuntimeError::LostOwner)
    ));
    let registry = registered_registry().unwrap();
    assert!(matches!(
        run(
            RuntimeStart {
                connection: &mut fixture.connection,
                case_root: fixture.root.path(),
                request: &request,
                registry: &registry,
                owner: &owner,
                submission: &StructureSubmission::from_registered(&request).unwrap(),
                cancel: &Arc::new(AtomicBool::new(false)),
            },
            vec![],
            vec![],
        ),
        Err(RuntimeError::LostOwner)
    ));
    let counts: (u64, u64, u64) =
        persistence_sqlite::test_fixtures::runtime_rows(&fixture.connection)
            .map(|r| (r.runs, r.activities, r.receipt_bodies))
            .unwrap();
    assert_eq!(counts, (0, 0, 0));
}

#[test]
fn queued_interrupted_cancelled_and_failed_runs_reject_runtime_execution() {
    for state in [
        RunState::Queued,
        RunState::Interrupted,
        RunState::Cancelled,
        RunState::Failed,
    ] {
        let mut fixture = Fixture::new();
        let request = fixture.request(vec![fixture.source("input", b"actual retained source")]);
        let creation = StructureRunRepo::new(&fixture.connection)
            .create(&runs::registration(
                &request,
                "state-run",
                "attempt",
                "owner",
            ))
            .unwrap();
        let owner = creation.run.registration.owner;
        if state != RunState::Queued {
            StructureRunRepo::new(&fixture.connection)
                .transition(&owner, RunState::Queued, RunState::Running)
                .unwrap();
            StructureRunRepo::new(&fixture.connection)
                .transition(&owner, RunState::Running, state)
                .unwrap();
        }
        let before = StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap();
        assert!(matches!(
            execute(&mut fixture, &request, &owner),
            Err(RuntimeError::LostOwner)
        ));
        assert_eq!(
            StructureRunRepo::new(&fixture.connection)
                .get(&owner.key)
                .unwrap()
                .unwrap(),
            before
        );
        assert_no_activities(&fixture, &owner);
    }
}

#[test]
fn foreign_runs_attempts_and_owners_cannot_authorize_reads() {
    let mut fixture = Fixture::new();
    let request = fixture.request(vec![fixture.source("input", b"actual owner-bound source")]);
    let owner = runs::running(
        &fixture.connection,
        &request,
        "authorized",
        "attempt",
        "owner",
    );
    let before = StructureRunRepo::new(&fixture.connection)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    let mut foreign_run = owner.clone();
    foreign_run.key.run_id = "foreign-run".into();
    let mut foreign_attempt = owner.clone();
    foreign_attempt.attempt_id = "foreign-attempt".into();
    let mut foreign_owner = owner.clone();
    foreign_owner.owner_id = "foreign-owner".into();
    for invalid in [foreign_run, foreign_attempt, foreign_owner] {
        assert!(matches!(
            execute(&mut fixture, &request, &invalid),
            Err(RuntimeError::LostOwner)
        ));
        assert_eq!(
            StructureRunRepo::new(&fixture.connection)
                .get(&owner.key)
                .unwrap()
                .unwrap(),
            before
        );
        assert_no_activities(&fixture, &owner);
    }
}

#[test]
fn another_real_case_cannot_use_the_original_cases_owner() {
    use domain::{CaseId, CaseMeta};
    use persistence_sqlite::repositories::CaseRepo;

    let mut fixture = Fixture::new();
    let request = fixture.request(vec![fixture.source("first-case", b"first case evidence")]);
    let owner = runs::running(
        &fixture.connection,
        &request,
        "case-run",
        "attempt",
        "owner",
    );
    let next_case = CaseId(uuid::Uuid::new_v4().to_string());
    CaseRepo::new(&fixture.connection)
        .create(&CaseMeta {
            id: next_case.clone(),
            name: "Independent case".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .unwrap();
    fixture.case_id = next_case;
    let request = fixture.request(vec![fixture.source("second-case", b"second case evidence")]);
    assert!(matches!(
        execute(&mut fixture, &request, &owner),
        Err(RuntimeError::LostOwner)
    ));
    assert_no_activities(&fixture, &owner);
}

#[test]
fn retry_rejects_the_historical_owner_and_records_real_reads_in_the_new_attempt() {
    let mut fixture = Fixture::new();
    let bytes = b"the same real RAW bytes are verified in two repository-owned attempts";
    let capture = fixture.source("retry-source", bytes);
    let request = fixture.request(vec![capture.clone()]);
    let prior = runs::running(
        &fixture.connection,
        &request,
        "retry-run",
        "first",
        "first-owner",
    );
    let prior_namespace = prior.activity_run_id().unwrap();
    let first = execute(&mut fixture, &request, &prior).unwrap();
    StructureRunRepo::new(&fixture.connection)
        .transition(&prior, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = RunOwner {
        key: prior.key.clone(),
        attempt_id: "second".into(),
        owner_id: "second-owner".into(),
    };
    StructureRunRepo::new(&fixture.connection)
        .retry(&prior, RunState::Interrupted, &next)
        .unwrap();
    StructureRunRepo::new(&fixture.connection)
        .transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .find_owner_by_activity_run_id(&request.case_id, &prior_namespace)
            .unwrap(),
        Some(prior.clone())
    );
    let before = StructureRunRepo::new(&fixture.connection)
        .get(&next.key)
        .unwrap()
        .unwrap();
    assert!(matches!(
        execute(&mut fixture, &request, &prior),
        Err(RuntimeError::LostOwner)
    ));
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&next.key)
            .unwrap()
            .unwrap(),
        before
    );
    let second = execute(&mut fixture, &request, &next).unwrap();
    assert_ne!(first.run_id, second.run_id);
    assert_ne!(
        first.target_results[0].evidence_ids,
        second.target_results[0].evidence_ids
    );
    let receipts = StructureReceiptRepo::new(&fixture.connection);
    for (owner, report) in [(&prior, &first), (&next, &second)] {
        assert_eq!(report.activities.len(), 2);
        assert_eq!(report.target_results[0].status, TargetStatus::Verified);
        let stored = StructureRunRepo::new(&fixture.connection)
            .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
            .unwrap();
        assert_eq!(stored.entries.len(), 2);
        for entry in &stored.entries {
            let activity = &entry.registration.activity;
            assert_eq!(activity.state, ActivityState::Succeeded);
            assert_eq!(activity.run_id, owner.activity_run_id().unwrap());
            assert!(report.activities.contains(activity));
            let receipt = receipts
                .get_for_run(owner, activity.output_receipt.as_deref().unwrap())
                .unwrap()
                .unwrap();
            let StoredStructureReceipt::Range(receipt) = receipt else {
                panic!("real RAW verification must store a range receipt");
            };
            assert_eq!(receipt.output_sha256, hex::encode(Sha256::digest(bytes)));
            assert_eq!(receipt.bytes_verified, bytes.len() as u64);
            assert_eq!(receipt.source_revision, capture.source);
        }
    }
    let events = StructureRunRepo::new(&fixture.connection)
        .list_events(&next.key, RunPageRequest::default())
        .unwrap();
    for owner in [&prior, &next] {
        assert_eq!(
            events
                .entries
                .iter()
                .filter(|event| event.attempt_id == owner.attempt_id
                    && matches!(
                        &event.event,
                        RunEvent::ActivityStateChanged {
                            state: ActivityState::Succeeded,
                            receipt: Some(_),
                            ..
                        }
                    ))
                .count(),
            2
        );
    }
}

#[test]
fn owner_loss_during_receipt_storage_aborts_the_receipt_activity_and_success_event() {
    let mut fixture = Fixture::new();
    let capture = fixture.source("interrupted", b"actual RAW bytes before owner interruption");
    let request = fixture.request(vec![capture.clone()]);
    let owner = runs::running(
        &fixture.connection,
        &request,
        "commit-run",
        "attempt",
        "owner",
    );
    let observations = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&observations);
    persistence_sqlite::test_fixtures::interrupt_owner_after_receipt_insert(
        &fixture.connection,
        move || {
            observed.fetch_add(1, Ordering::AcqRel);
        },
    )
    .unwrap();
    let outcome = execute(&mut fixture, &request, &owner);
    assert!(
        matches!(
            &outcome,
            Err(RuntimeError::RunStorage(RunRepoError::LostOwner))
        ),
        "{:?}",
        outcome.as_ref().err()
    );
    assert_eq!(observations.load(Ordering::Acquire), 1);
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Running
    );
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get_attempt(&owner.key, &owner.attempt_id)
            .unwrap()
            .unwrap()
            .state,
        RunState::Running
    );
    let activities = StructureRunRepo::new(&fixture.connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(activities.entries.len(), 1);
    let activity = &activities.entries[0].registration.activity;
    assert_eq!(activity.state, ActivityState::Running);
    assert_eq!(activity.output_receipt, None);
    let events = StructureRunRepo::new(&fixture.connection)
        .list_events(&owner.key, RunPageRequest::default())
        .unwrap();
    assert_eq!(events.entries.len(), 6);
    assert!(events.entries.iter().all(|event| !matches!(
        &event.event,
        RunEvent::ActivityStateChanged {
            state: ActivityState::Succeeded,
            ..
        }
    )));
    assert!(StructureReceiptRepo::new(&fixture.connection)
        .list(
            &StructureReceiptScope {
                owner,
                source_revision: capture.source,
            },
            Default::default(),
        )
        .unwrap()
        .entries
        .is_empty());
    assert!(!fixture.connection.in_transaction());
}
