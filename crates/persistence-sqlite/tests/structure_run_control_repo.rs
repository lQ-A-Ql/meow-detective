#[path = "support/structure_run_control_fixture.rs"]
mod fixture;

#[path = "structure_run_control_repo/selection.rs"]
mod selection;

use std::{
    collections::BTreeSet,
    sync::{Arc, Barrier},
    time::Duration,
};

use domain::structure::RunState;
use persistence_sqlite::repositories::{
    job_repo::JobRepo,
    structure_run_control_repo::{
        RunControlError, RunControlScope, RunControlSnapshot, StructureRunControlRepo,
    },
    structure_run_repo::StructureRunRepo,
};
use rusqlite::{params, Transaction, TransactionBehavior};

use fixture::Fixture;

#[test]
fn cancellation_is_a_bounded_monotonic_intent_for_its_owned_attempt() {
    let fixture = Fixture::new();
    let owner = &fixture.run.registration.owner;
    let controls = StructureRunControlRepo::new(&fixture.connection);
    assert_eq!(
        controls.snapshot(owner).unwrap(),
        RunControlSnapshot::default()
    );
    assert!(controls.cancel(owner, &fixture.target(0)).unwrap());
    assert!(!controls.cancel(owner, &fixture.target(0)).unwrap());
    assert!(controls.cancel(owner, &fixture.target(1)).unwrap());
    assert_eq!(
        controls.snapshot(owner).unwrap().cancellation,
        Some(RunControlScope::Targets {
            target_ids: fixture
                .targets
                .iter()
                .map(|target| target.identity().unwrap())
                .collect(),
        })
    );
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Queued
    );
    assert_eq!(
        JobRepo::new(&fixture.connection)
            .find_by_id(&fixture.job)
            .unwrap()
            .unwrap()
            .status,
        "pending"
    );
    assert!(controls.cancel(owner, &RunControlScope::Run).unwrap());
    assert_eq!(
        controls.snapshot(owner).unwrap().cancellation,
        Some(RunControlScope::Run)
    );
    assert!(!controls.cancel(owner, &fixture.target(0)).unwrap());
    assert!(fixture
        .connection
        .execute(
            "DELETE FROM structure_run_cancellations WHERE case_id=?1",
            [&owner.key.case_id],
        )
        .is_err());
}

#[test]
fn unknown_target_and_foreign_owner_cannot_write_cancellation_intent() {
    let fixture = Fixture::new();
    let controls = StructureRunControlRepo::new(&fixture.connection);
    assert!(controls
        .bootstrap_aliases(&fixture.run.registration.owner)
        .unwrap()
        .is_empty());
    let owner = &fixture.run.registration.owner;
    let unknown = RunControlScope::Targets {
        target_ids: BTreeSet::from(["unknown-target".into()]),
    };
    assert!(matches!(
        controls.cancel(owner, &unknown),
        Err(RunControlError::UnknownTarget)
    ));
    assert!(matches!(
        controls.validate_request_scope(owner, &unknown),
        Err(RunControlError::UnknownTarget)
    ));
    let mut foreign = owner.clone();
    foreign.owner_id = "foreign-owner".into();
    assert!(matches!(
        controls.cancel(&foreign, &fixture.target(0)),
        Err(RunControlError::LostOwner)
    ));
    assert!(matches!(
        controls.bootstrap_aliases(&foreign),
        Err(RunControlError::LostOwner)
    ));
    assert!(controls.snapshot(owner).unwrap().cancellation.is_none());
    assert!(RunControlScope::Targets {
        target_ids: BTreeSet::new()
    }
    .validate()
    .is_err());
    assert!(RunControlScope::Targets {
        target_ids: BTreeSet::from(["x".repeat(513)])
    }
    .validate()
    .is_err());
}

#[test]
fn concurrent_cancellation_connections_preserve_both_exact_target_intents() {
    let fixture = Fixture::new();
    let barrier = Arc::new(Barrier::new(2));
    let owner = fixture.run.registration.owner.clone();
    let results = std::thread::scope(|threads| {
        let workers = (0..2)
            .map(|index| {
                let path = fixture.path();
                let scope = fixture.target(index);
                let owner = owner.clone();
                let barrier = Arc::clone(&barrier);
                threads.spawn(move || {
                    let connection = persistence_sqlite::open_existing(&path).unwrap();
                    connection.busy_timeout(Duration::from_secs(5)).unwrap();
                    barrier.wait();
                    StructureRunControlRepo::new(&connection).cancel(&owner, &scope)
                })
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results, [true, true]);
    let snapshot = StructureRunControlRepo::new(&fixture.connection)
        .snapshot(&owner)
        .unwrap();
    let Some(RunControlScope::Targets { target_ids }) = snapshot.cancellation else {
        panic!("two target requests must remain target-scoped");
    };
    assert_eq!(
        target_ids,
        fixture
            .targets
            .iter()
            .map(|target| target.identity().unwrap())
            .collect()
    );
}

#[test]
fn retry_reuses_the_original_job_and_records_immutable_selection_and_history() {
    let fixture = Fixture::new();
    fixture.cancel_attempt();
    let previous = &fixture.run.registration.owner;
    let next = fixture.next("selected");
    let controls = StructureRunControlRepo::new(&fixture.connection);
    let result = controls
        .retry(
            previous,
            RunState::Cancelled,
            &next,
            &fixture.target(0),
            "retry-selected",
        )
        .unwrap();
    assert!(result.created);
    assert_eq!(result.attempt.number, 2);
    assert_eq!(
        controls.snapshot(&next).unwrap(),
        RunControlSnapshot {
            selection: Some(fixture.target(0)),
            cancellation: None,
            retry_from: Some(previous.clone()),
        }
    );
    let run = StructureRunRepo::new(&fixture.connection)
        .get(&previous.key)
        .unwrap()
        .unwrap();
    assert_eq!(run.registration.request, fixture.run.registration.request);
    assert_eq!(
        run.registration.job_id.as_deref(),
        Some(fixture.job.0.as_str())
    );
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get_attempt(&previous.key, &previous.attempt_id)
            .unwrap()
            .unwrap()
            .state,
        RunState::Cancelled
    );
    let job = JobRepo::new(&fixture.connection)
        .find_by_id(&fixture.job)
        .unwrap()
        .unwrap();
    assert_eq!(job.status, "pending");
    assert!(job.finished_at.is_none());
    assert!(
        !controls
            .retry(
                previous,
                RunState::Cancelled,
                &next,
                &fixture.target(0),
                "retry-selected"
            )
            .unwrap()
            .created
    );
    assert!(matches!(
        controls.retry(
            previous,
            RunState::Cancelled,
            &next,
            &fixture.target(1),
            "retry-selected"
        ),
        Err(RunControlError::Conflict)
    ));
    assert!(matches!(
        controls.snapshot(previous),
        Err(RunControlError::LostOwner)
    ));
    assert!(fixture
        .connection
        .execute(
            "UPDATE structure_run_retry_intents SET scope_json=?1",
            [r#"{"kind":"run"}"#]
        )
        .is_err());
}

#[test]
fn concurrent_same_key_retries_create_one_attempt_and_one_job_readmission() {
    let fixture = Fixture::new();
    fixture.cancel_attempt();
    let barrier = Arc::new(Barrier::new(2));
    let previous = fixture.run.registration.owner.clone();
    let next = fixture.next("race");
    let results = std::thread::scope(|threads| {
        let workers = (0..2)
            .map(|_| {
                let path = fixture.path();
                let previous = previous.clone();
                let next = next.clone();
                let barrier = Arc::clone(&barrier);
                let scope = fixture.target(0);
                threads.spawn(move || {
                    let connection = persistence_sqlite::open_existing(&path).unwrap();
                    connection.busy_timeout(Duration::from_secs(5)).unwrap();
                    barrier.wait();
                    StructureRunControlRepo::new(&connection).retry(
                        &previous,
                        RunState::Cancelled,
                        &next,
                        &scope,
                        "same-retry-key",
                    )
                })
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results.iter().filter(|result| result.created).count(), 1);
    assert_eq!(results[0].attempt, results[1].attempt);
    let counts: (u64, u64, u64) = fixture
        .connection
        .query_row(
            "SELECT (SELECT COUNT(*) FROM structure_run_attempts),
                (SELECT COUNT(*) FROM structure_run_retry_intents),(SELECT COUNT(*) FROM jobs)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(counts, (2, 1, 1));
}

#[test]
fn concurrent_distinct_retries_fence_the_losing_previous_owner() {
    let fixture = Fixture::new();
    fixture.cancel_attempt();
    let barrier = Arc::new(Barrier::new(2));
    let results = std::thread::scope(|threads| {
        let workers = (0..2)
            .map(|index| {
                let path = fixture.path();
                let previous = fixture.run.registration.owner.clone();
                let next = fixture.next(&format!("racer-{index}"));
                let scope = fixture.target(index);
                let barrier = Arc::clone(&barrier);
                threads.spawn(move || {
                    let connection = persistence_sqlite::open_existing(&path).unwrap();
                    connection.busy_timeout(Duration::from_secs(5)).unwrap();
                    barrier.wait();
                    StructureRunControlRepo::new(&connection).retry(
                        &previous,
                        RunState::Cancelled,
                        &next,
                        &scope,
                        &format!("retry-key-{index}"),
                    )
                })
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert!(results
        .iter()
        .any(|result| matches!(result, Err(RunControlError::LostOwner))));
    let count: u64 = fixture
        .connection
        .query_row(
            "SELECT COUNT(*) FROM structure_run_retry_intents",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn immediate_completion_transaction_prevents_a_late_cancellation_write() {
    let fixture = Fixture::new();
    let owner = fixture.run.registration.owner.clone();
    let writer_connection = persistence_sqlite::open_existing(&fixture.path()).unwrap();
    writer_connection
        .busy_timeout(Duration::from_secs(5))
        .unwrap();
    let transaction =
        Transaction::new_unchecked(&fixture.connection, TransactionBehavior::Immediate).unwrap();
    assert!(StructureRunControlRepo::new(&transaction)
        .snapshot(&owner)
        .unwrap()
        .cancellation
        .is_none());
    let barrier = Arc::new(Barrier::new(2));
    let scope = fixture.target(0);
    let writer_owner = owner.clone();
    let writer_barrier = Arc::clone(&barrier);
    let writer = std::thread::spawn(move || {
        writer_barrier.wait();
        StructureRunControlRepo::new(&writer_connection).cancel(&writer_owner, &scope)
    });
    barrier.wait();
    StructureRunRepo::new(&transaction)
        .transition_in_transaction(&owner, RunState::Queued, RunState::Cancelled)
        .unwrap();
    transaction.commit().unwrap();
    assert!(matches!(
        writer.join().unwrap(),
        Err(RunControlError::LostOwner)
    ));
    let count: u64 = fixture
        .connection
        .query_row(
            "SELECT COUNT(*) FROM structure_run_cancellations WHERE case_id=?1 AND run_id=?2",
            params![owner.key.case_id, owner.key.run_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn a_colliding_historical_attempt_rejects_retry_without_readmitting_the_original_job() {
    let fixture = Fixture::new();
    fixture.cancel_attempt();
    let controls = StructureRunControlRepo::new(&fixture.connection);
    let original = &fixture.run.registration.owner;
    let second = fixture.next("second");
    controls
        .retry(
            original,
            RunState::Cancelled,
            &second,
            &fixture.target(0),
            "second-attempt",
        )
        .unwrap();
    controls.cancel(&second, &RunControlScope::Run).unwrap();
    StructureRunRepo::new(&fixture.connection)
        .transition(&second, RunState::Queued, RunState::Cancelled)
        .unwrap();
    JobRepo::new(&fixture.connection)
        .cancel(&fixture.job, "Second attempt cancelled")
        .unwrap();
    assert!(matches!(
        controls.retry(
            &second,
            RunState::Cancelled,
            original,
            &fixture.target(0),
            "colliding-history",
        ),
        Err(RunControlError::Run(
            persistence_sqlite::repositories::structure_run_repo::RunRepoError::Conflict(
                "attempt_id"
            )
        ))
    ));
    let current = StructureRunRepo::new(&fixture.connection)
        .get(&original.key)
        .unwrap()
        .unwrap();
    assert_eq!(current.registration.owner, second);
    assert_eq!(current.state, RunState::Cancelled);
    assert!(controls
        .find_retry(&original.key, "colliding-history")
        .unwrap()
        .is_none());
    assert_eq!(
        JobRepo::new(&fixture.connection)
            .find_by_id(&fixture.job)
            .unwrap()
            .unwrap()
            .status,
        "cancelled"
    );
}

#[test]
fn a_registered_input_uses_its_actual_source_subject_for_content_control() {
    use domain::structure::{
        canonical_identity, RunRequestEnvelope, StructureGoal, StructureInputRef,
        StructureSubmission,
    };
    let fixture = Fixture::new();
    let mut registration = fixture.run.registration.clone();
    let mut submission: StructureSubmission =
        serde_json::from_value(registration.request.payload.clone()).unwrap();
    submission.targets.clear();
    submission.goals = BTreeSet::from([StructureGoal::Inventory]);
    submission.validate().unwrap();
    let input_id = submission.inputs[0].identity().unwrap();
    let StructureInputRef::Registered { capture } = &submission.inputs[0] else {
        unreachable!()
    };
    let source_id = canonical_identity("source-capture-v1", capture).unwrap();
    registration.owner = fixture.next("automatic");
    registration.owner.key.run_id = "automatic-content-run".into();
    registration.client_request_key = "automatic-content-request".into();
    registration.request = RunRequestEnvelope::from_json(
        "structure-submission-v1",
        submission.fingerprint().unwrap(),
        &serde_json::to_string(&submission).unwrap(),
    )
    .unwrap();
    StructureRunRepo::new(&fixture.connection)
        .create(&registration)
        .unwrap();
    let controls = StructureRunControlRepo::new(&fixture.connection);
    assert!(matches!(
        controls.cancel(
            &registration.owner,
            &RunControlScope::Targets {
                target_ids: BTreeSet::from([input_id]),
            },
        ),
        Err(RunControlError::UnknownTarget)
    ));
    let scope = RunControlScope::Targets {
        target_ids: BTreeSet::from([source_id]),
    };
    assert!(controls.cancel(&registration.owner, &scope).unwrap());
    assert_eq!(
        controls.snapshot(&registration.owner).unwrap().cancellation,
        Some(scope)
    );
}

#[test]
fn deleting_a_case_cascades_control_history_and_preserves_another_case() {
    use domain::CaseId;
    use persistence_sqlite::repositories::{
        case_repo::CaseRepo, structure_run_control_repo::RunAttemptSelection,
    };
    let fixture = Fixture::new();
    fixture.cancel_attempt();
    let previous = &fixture.run.registration.owner;
    let next = fixture.next("case-removal");
    let controls = StructureRunControlRepo::new(&fixture.connection);
    controls
        .retry(
            previous,
            RunState::Cancelled,
            &next,
            &fixture.target(0),
            "case-removal",
        )
        .unwrap();
    let RunControlScope::Targets { target_ids } = fixture.target(0) else {
        unreachable!()
    };
    controls
        .record_attempt_selection(
            &next,
            &RunAttemptSelection {
                target_ids,
                work_keys: BTreeSet::new(),
                input_source_ids: BTreeSet::from(["control-source".into()]),
            },
        )
        .unwrap();
    controls.cancel(&next, &fixture.target(0)).unwrap();
    fixture
        .connection
        .execute(
            "INSERT INTO cases(id,name) VALUES('unrelated-control-case','Other case')",
            [],
        )
        .unwrap();
    for table in [
        "structure_run_cancellations",
        "structure_run_retry_intents",
        "structure_run_attempt_selections",
        "structure_run_selection_members",
    ] {
        let count: u64 = fixture
            .connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(count > 0, "{table}");
        assert!(fixture
            .connection
            .execute(&format!("DELETE FROM {table}"), [])
            .is_err());
    }
    CaseRepo::new(&fixture.connection)
        .delete(&CaseId(previous.key.case_id.clone()))
        .unwrap();
    for table in [
        "structure_run_cancellations",
        "structure_run_retry_intents",
        "structure_run_attempt_selections",
        "structure_run_selection_members",
        "structure_runs",
        "structure_run_attempts",
    ] {
        let count: u64 = fixture
            .connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
    assert!(CaseRepo::new(&fixture.connection)
        .find_by_id(&CaseId("unrelated-control-case".into()))
        .unwrap()
        .is_some());
    let violations: u64 = fixture
        .connection
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(violations, 0);
}
