#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_runtime_run.rs"]
mod runs;

use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

use domain::structure::{ActivityState, RunOwner, RunState, StructureRequest, TargetStatus};
use persistence_sqlite::repositories::{
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo, StructureReceiptScope},
    structure_run_repo::{RunEvent, RunPageRequest, StructureRunRepo},
};
use rusqlite::functions::FunctionFlags;
use sha2::{Digest, Sha256};
use structure_runtime::structure_runtime::{
    registered_registry, registered_source_seed, run, source_scope_id, RuntimeError, RuntimeReport,
    RuntimeStart,
};

use fixture::Fixture;

fn execute(
    fixture: &Fixture,
    request: &StructureRequest,
    activity_run_id: &str,
    attempt_id: &str,
    owner_id: &str,
) -> Result<RuntimeReport, RuntimeError> {
    let scope = source_scope_id(request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request,
            registry: &registered_registry().unwrap(),
            run_id: activity_run_id,
            attempt_id,
            owner_id,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        seeds,
        vec![],
    )
}

fn assert_no_activities(fixture: &Fixture, owner: &RunOwner) {
    let repository = StructureRunRepo::new(&fixture.connection);
    assert!(repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .is_empty());
    let counts: (u64, u64, u64) = fixture
        .connection
        .query_row(
            "SELECT (SELECT COUNT(*) FROM structure_activities),
                (SELECT COUNT(*) FROM structure_run_activity_definitions),
                (SELECT COUNT(*) FROM structure_receipt_bodies)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(counts, (0, 0, 0));
    assert!(fixture.connection.is_autocommit());
}

#[test]
fn missing_run_owner_rejects_real_raw_work_and_an_empty_execution() {
    let fixture = Fixture::new();
    let capture = fixture.source("unregistered", b"actual RAW content without a run owner");
    let request = fixture.request(vec![capture.clone()]);
    assert!(matches!(
        execute(&fixture, &request, "missing-run", "attempt", "owner"),
        Err(RuntimeError::LostOwner)
    ));
    let registry = registered_registry().unwrap();
    assert!(matches!(
        run(
            RuntimeStart {
                connection: &fixture.connection,
                case_root: fixture.root.path(),
                request: &request,
                registry: &registry,
                run_id: "missing-run",
                attempt_id: "attempt",
                owner_id: "owner",
                cancel: &Arc::new(AtomicBool::new(false)),
            },
            vec![],
            vec![],
        ),
        Err(RuntimeError::LostOwner)
    ));
    let counts: (u64, u64, u64) = fixture
        .connection
        .query_row(
            "SELECT (SELECT COUNT(*) FROM structure_runs),
                (SELECT COUNT(*) FROM structure_activities),
                (SELECT COUNT(*) FROM structure_receipt_bodies)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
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
        let fixture = Fixture::new();
        let request = fixture.request(vec![fixture.source("input", b"actual retained source")]);
        let repository = StructureRunRepo::new(&fixture.connection);
        let creation = repository
            .create(&runs::registration(
                &request,
                "state-run",
                "attempt",
                "owner",
            ))
            .unwrap();
        let owner = creation.run.registration.owner;
        if state != RunState::Queued {
            repository
                .transition(&owner, RunState::Queued, RunState::Running)
                .unwrap();
            repository
                .transition(&owner, RunState::Running, state)
                .unwrap();
        }
        let before = repository.get(&owner.key).unwrap().unwrap();
        assert!(matches!(
            execute(
                &fixture,
                &request,
                &owner.activity_run_id().unwrap(),
                &owner.attempt_id,
                &owner.owner_id,
            ),
            Err(RuntimeError::LostOwner)
        ));
        assert_eq!(repository.get(&owner.key).unwrap().unwrap(), before);
        assert_no_activities(&fixture, &owner);
    }
}

#[test]
fn public_run_ids_foreign_attempts_and_foreign_owners_cannot_authorize_reads() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![fixture.source("input", b"actual owner-bound source")]);
    let owner = runs::running(
        &fixture.connection,
        &request,
        "authorized",
        "attempt",
        "owner",
    );
    let activity_run_id = owner.activity_run_id().unwrap();
    let repository = StructureRunRepo::new(&fixture.connection);
    let before = repository.get(&owner.key).unwrap().unwrap();
    for (namespace, attempt_id, owner_id) in [
        (owner.key.run_id.as_str(), "attempt", "owner"),
        (activity_run_id.as_str(), "foreign-attempt", "owner"),
        (activity_run_id.as_str(), "attempt", "foreign-owner"),
    ] {
        assert!(matches!(
            execute(&fixture, &request, namespace, attempt_id, owner_id),
            Err(RuntimeError::LostOwner)
        ));
        assert_eq!(repository.get(&owner.key).unwrap().unwrap(), before);
        assert_no_activities(&fixture, &owner);
    }
}

#[test]
fn another_real_case_cannot_use_the_original_cases_activity_namespace() {
    use domain::{CaseId, CaseMeta};
    use persistence_sqlite::repositories::case_repo::CaseRepo;

    let mut fixture = Fixture::new();
    let request = fixture.request(vec![fixture.source("first-case", b"first case evidence")]);
    let owner = runs::running(
        &fixture.connection,
        &request,
        "case-run",
        "attempt",
        "owner",
    );
    let activity_run_id = owner.activity_run_id().unwrap();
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
        execute(
            &fixture,
            &request,
            &activity_run_id,
            &owner.attempt_id,
            &owner.owner_id,
        ),
        Err(RuntimeError::LostOwner)
    ));
    assert_no_activities(&fixture, &owner);
}

#[test]
fn retry_rejects_the_historical_owner_and_records_real_reads_in_the_new_attempt() {
    let fixture = Fixture::new();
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
    let first = execute(
        &fixture,
        &request,
        &prior_namespace,
        &prior.attempt_id,
        &prior.owner_id,
    )
    .unwrap();
    let repository = StructureRunRepo::new(&fixture.connection);
    repository
        .transition(&prior, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = RunOwner {
        key: prior.key.clone(),
        attempt_id: "second".into(),
        owner_id: "second-owner".into(),
    };
    repository
        .retry(&prior, RunState::Interrupted, &next)
        .unwrap();
    repository
        .transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    assert_eq!(
        repository
            .find_owner_by_activity_run_id(&request.case_id, &prior_namespace)
            .unwrap(),
        Some(prior.clone())
    );
    let before = repository.get(&next.key).unwrap().unwrap();
    assert!(matches!(
        execute(
            &fixture,
            &request,
            &prior_namespace,
            &prior.attempt_id,
            &prior.owner_id,
        ),
        Err(RuntimeError::LostOwner)
    ));
    assert_eq!(repository.get(&next.key).unwrap().unwrap(), before);
    let second = execute(
        &fixture,
        &request,
        &next.activity_run_id().unwrap(),
        &next.attempt_id,
        &next.owner_id,
    )
    .unwrap();
    assert_ne!(first.run_id, second.run_id);
    assert_ne!(
        first.target_results[0].evidence_ids,
        second.target_results[0].evidence_ids
    );
    let receipts = StructureReceiptRepo::new(&fixture.connection);
    for (owner, report) in [(&prior, &first), (&next, &second)] {
        assert_eq!(report.activities.len(), 2);
        assert_eq!(report.target_results[0].status, TargetStatus::Verified);
        let stored = repository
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
    let events = repository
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
    let fixture = Fixture::new();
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
    fixture
        .connection
        .create_scalar_function(
            "record_owner_interruption",
            0,
            FunctionFlags::SQLITE_UTF8,
            move |_| {
                observed.fetch_add(1, Ordering::AcqRel);
                Ok(0i64)
            },
        )
        .unwrap();
    fixture
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER interrupt_receipt_owner
             AFTER INSERT ON structure_receipt_runs BEGIN
                UPDATE structure_runs SET state='interrupted'
                    WHERE case_id=NEW.case_id AND run_id=NEW.run_id
                        AND current_attempt_id=NEW.attempt_id AND owner_id=NEW.owner_id;
                UPDATE structure_run_attempts SET state='interrupted'
                    WHERE case_id=NEW.case_id AND run_id=NEW.run_id
                        AND attempt_id=NEW.attempt_id AND owner_id=NEW.owner_id;
                SELECT record_owner_interruption();
             END;",
        )
        .unwrap();
    let outcome = execute(
        &fixture,
        &request,
        &owner.activity_run_id().unwrap(),
        &owner.attempt_id,
        &owner.owner_id,
    );
    assert!(
        matches!(&outcome, Err(RuntimeError::LostOwner)),
        "{:?}",
        outcome.as_ref().err()
    );
    assert_eq!(observations.load(Ordering::Acquire), 1);
    let repository = StructureRunRepo::new(&fixture.connection);
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Running
    );
    assert_eq!(
        repository
            .get_attempt(&owner.key, &owner.attempt_id)
            .unwrap()
            .unwrap()
            .state,
        RunState::Running
    );
    let activities = repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(activities.entries.len(), 1);
    let activity = &activities.entries[0].registration.activity;
    assert_eq!(activity.state, ActivityState::Running);
    assert_eq!(activity.output_receipt, None);
    let events = repository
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
    assert!(fixture.connection.is_autocommit());
}
