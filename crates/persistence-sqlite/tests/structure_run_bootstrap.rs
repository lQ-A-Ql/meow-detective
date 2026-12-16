#[path = "support/structure_run_bootstrap_fixture.rs"]
mod fixture;

use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity_digest, ActivityState, BootstrapActivityDefinition, ByteRange,
    CancellationScope, RunState, TargetFailure,
};
use persistence_sqlite::repositories::{
    structure_activity_repo::StructureActivityRepo,
    structure_intake_repo::{StructureIntakeError, StructureIntakeRepo},
    structure_run_input_repo::StructureRunInputRepo,
    structure_run_repo::{
        RunActivityRegistration, RunActivityUpdate, RunEvent, RunPageRequest, RunRepoError,
        StructureRunRepo,
    },
};
use persistence_sqlite::CaseWriteSession;

use fixture::Fixture;

fn complete_standard(
    fixture: &Fixture,
    registration: &RunActivityRegistration,
    record_target: bool,
) {
    let target: domain::structure::TargetSelector =
        serde_json::from_value(registration.definition["subject"]["selector"].clone()).unwrap();
    let range = match target {
        domain::structure::TargetSelector::Block { range, .. } => range,
        _ => unreachable!(),
    };
    let result = fixture.verified_target(range);
    fixture.start(&registration.activity.work_key);
    let mut connection =
        CaseWriteSession::open_existing(&fixture.root.path().join("app.db")).unwrap();
    connection
        .with_immediate_tx(|transaction| {
            let repo = StructureRunRepo::new(transaction);
            repo.transition_activity_in_transaction(
                &fixture.owner,
                RunActivityUpdate {
                    work_key: &registration.activity.work_key,
                    expected: ActivityState::Running,
                    next: ActivityState::Succeeded,
                    receipt: Some(&fixture.content_receipt.id),
                    failure: None,
                },
            )?;
            if record_target {
                repo.record_target_in_transaction(&fixture.owner, &result)?;
            }
            Ok::<_, RunRepoError>(())
        })
        .unwrap();
}

#[test]
fn typed_bootstrap_registration_uses_common_activity_identity_dependencies_and_events() {
    let mut fixture = Fixture::new(2, false);
    let parent = fixture.definitions[0].key().unwrap();
    fixture.definitions[1].dependencies.insert(parent.clone());
    assert_eq!(fixture.register(), 2);
    let repo = StructureRunRepo::new(&fixture.connection);
    let sequence = repo
        .get(&fixture.owner.key)
        .unwrap()
        .unwrap()
        .event_sequence;
    assert_eq!(fixture.register(), 0);
    assert_eq!(
        repo.get(&fixture.owner.key)
            .unwrap()
            .unwrap()
            .event_sequence,
        sequence
    );
    let page = repo
        .list_activities(
            &fixture.owner.key,
            &fixture.owner.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap();
    assert_eq!(page.entries.len(), 2);
    for definition in &fixture.definitions {
        let record = page
            .entries
            .iter()
            .find(|record| record.registration.activity.work_key == definition.key().unwrap())
            .unwrap();
        assert_eq!(
            record.registration.activity.target_id,
            definition.input_subject_id
        );
        assert_eq!(
            record.registration.activity.definition_sha256,
            definition.definition_digest().unwrap()
        );
        assert_eq!(
            record.registration.definition,
            serde_json::to_value(definition).unwrap()
        );
        assert_eq!(record.registration.dependencies, definition.dependencies);
        assert_eq!(record.registration.activity.state, ActivityState::Pending);
    }
    assert_eq!(
        repo.dependencies(&fixture.owner.key, &fixture.definitions[1].key().unwrap())
            .unwrap(),
        BTreeSet::from([parent]),
    );
}

#[test]
fn frozen_ticket_replay_preserves_actual_producer_with_a_different_running_owner() {
    let fixture = Fixture::new(1, true);
    let result = fixture.frozen(0, "original-freeze-producer");
    assert_eq!(fixture.register(), 1);
    fixture.record_input(0, &result);
    let saved = StructureRunInputRepo::new(&fixture.connection)
        .find(
            &fixture.owner,
            &fixture.definitions[0].bootstrap.input.ticket_id,
        )
        .unwrap()
        .unwrap();
    assert_eq!(saved.owner, fixture.owner);
    assert_eq!(saved.intake_owner_id, "original-freeze-producer");
    assert_eq!(saved.result, result);
    let standard = fixture.standard(BTreeSet::new(), fixture.full_range());
    let repo = StructureRunRepo::new(&fixture.connection);
    repo.register_activities(&fixture.owner, std::slice::from_ref(&standard))
        .unwrap();
    complete_standard(&fixture, &standard, true);
    repo.transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .unwrap();
}

#[test]
fn unknown_kind_is_rejected_even_when_a_standard_definition_would_parse() {
    let fixture = Fixture::new(0, false);
    let repo = StructureRunRepo::new(&fixture.connection);
    for kind in [
        serde_json::json!("unknown"),
        serde_json::Value::Null,
        serde_json::json!(42),
    ] {
        let mut standard = fixture.standard(BTreeSet::new(), fixture.full_range());
        standard.definition["kind"] = kind;
        standard.activity.definition_sha256 =
            canonical_identity_digest("structure-activity-definition-v1", &standard.definition)
                .unwrap();
        assert!(matches!(
            repo.register_activities(&fixture.owner, &[standard]),
            Err(RunRepoError::Invalid("unknown activity definition kind"))
        ));
    }
    assert_eq!(
        repo.get(&fixture.owner.key)
            .unwrap()
            .unwrap()
            .event_sequence,
        2
    );
}

#[test]
fn bootstrap_kind_never_tries_the_standard_definition_schema() {
    let fixture = Fixture::new(0, false);
    let mut standard = fixture.standard(BTreeSet::new(), fixture.full_range());
    standard.definition["kind"] = serde_json::json!("source_bootstrap");
    standard.activity.definition_sha256 =
        canonical_identity_digest("structure-activity-definition-v1", &standard.definition)
            .unwrap();
    assert!(StructureRunRepo::new(&fixture.connection)
        .register_activities(&fixture.owner, &[standard])
        .is_err());
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&fixture.owner.key)
            .unwrap()
            .unwrap()
            .event_sequence,
        2
    );
}

#[test]
fn standard_untagged_schema_keeps_target_validation_and_activity_completion() {
    let fixture = Fixture::new(0, true);
    let standard = fixture.standard(BTreeSet::new(), fixture.full_range());
    assert!(standard.definition.get("kind").is_none());
    let repo = StructureRunRepo::new(&fixture.connection);
    assert_eq!(
        repo.register_activities(&fixture.owner, std::slice::from_ref(&standard))
            .unwrap(),
        1
    );
    complete_standard(&fixture, &standard, true);
    repo.transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .unwrap();
}

#[test]
fn request_and_ticket_authorization_are_checked_before_any_bootstrap_registration() {
    let fixture = Fixture::new(1, false);
    let original = &fixture.definitions[0];
    let mut changed = original.bootstrap.clone();
    changed.request_sha256 = canonical_identity_digest("another-request", &"different").unwrap();
    let unauthorized =
        BootstrapActivityDefinition::new(changed, "1", "bootstrap-policy-v1", BTreeSet::new())
            .unwrap();
    let repo = StructureRunRepo::new(&fixture.connection);
    assert!(repo
        .register_bootstrap_activities(&fixture.owner, &[unauthorized])
        .is_err());
    let mut wrong = fixture.owner.clone();
    wrong.owner_id = "different-run-owner".into();
    assert!(matches!(
        repo.register_bootstrap_activities(&wrong, std::slice::from_ref(original)),
        Err(RunRepoError::LostOwner)
    ));
    assert_eq!(
        repo.get(&fixture.owner.key)
            .unwrap()
            .unwrap()
            .event_sequence,
        2
    );
    assert!(repo
        .list_activities(
            &fixture.owner.key,
            &fixture.owner.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap()
        .entries
        .is_empty());
}

#[test]
fn missing_and_cyclic_bootstrap_dependencies_leave_no_records_or_events() {
    let fixture = Fixture::new(2, false);
    let repo = StructureRunRepo::new(&fixture.connection);
    let mut missing = fixture.definitions[0].clone();
    missing
        .dependencies
        .insert(fixture.definitions[1].key().unwrap());
    assert!(repo
        .register_bootstrap_activities(&fixture.owner, &[missing])
        .is_err());
    let mut cyclic = fixture.definitions.clone();
    cyclic[0]
        .dependencies
        .insert(fixture.definitions[1].key().unwrap());
    cyclic[1]
        .dependencies
        .insert(fixture.definitions[0].key().unwrap());
    assert!(matches!(
        repo.register_bootstrap_activities(&fixture.owner, &cyclic),
        Err(RunRepoError::DependencyCycle)
    ));
    assert!(repo
        .list_activities(
            &fixture.owner.key,
            &fixture.owner.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap()
        .entries
        .is_empty());
    assert_eq!(
        repo.get(&fixture.owner.key)
            .unwrap()
            .unwrap()
            .event_sequence,
        2
    );
}

#[test]
fn standard_dependency_waits_for_the_common_bootstrap_success_state() {
    let fixture = Fixture::new(1, true);
    fixture.register();
    let input_key = fixture.definitions[0].key().unwrap();
    let standard = fixture.standard(BTreeSet::from([input_key]), fixture.full_range());
    let repo = StructureRunRepo::new(&fixture.connection);
    repo.register_activities(&fixture.owner, std::slice::from_ref(&standard))
        .unwrap();
    assert!(repo
        .transition_activity(
            &fixture.owner,
            RunActivityUpdate {
                work_key: &standard.activity.work_key,
                expected: ActivityState::Pending,
                next: ActivityState::Ready,
                receipt: None,
                failure: None,
            }
        )
        .is_err());
    let frozen = fixture.frozen(0, &fixture.owner.owner_id);
    fixture.record_input(0, &frozen);
    complete_standard(&fixture, &standard, true);
    repo.transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .unwrap();
}

#[test]
fn successful_content_with_a_failed_input_finishes_partial() {
    let fixture = Fixture::new(1, true);
    fixture.register();
    let failed = fixture.failed(0, TargetFailure::IoUnavailable);
    fixture.record_input(0, &failed);
    fixture.record_content();
    let repo = StructureRunRepo::new(&fixture.connection);
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .is_err());
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Failed)
        .is_err());
    repo.transition(&fixture.owner, RunState::Running, RunState::Partial)
        .unwrap();
    assert_eq!(
        repo.get(&fixture.owner.key).unwrap().unwrap().state,
        RunState::Partial
    );
}

#[test]
fn all_input_failures_without_content_finish_failed() {
    let fixture = Fixture::new(2, false);
    fixture.register();
    for index in 0..2 {
        fixture.record_input(index, &fixture.failed(index, TargetFailure::IoUnavailable));
    }
    let repo = StructureRunRepo::new(&fixture.connection);
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .is_err());
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Partial)
        .is_err());
    repo.transition(&fixture.owner, RunState::Running, RunState::Failed)
        .unwrap();
}

#[test]
fn all_frozen_inputs_without_content_targets_cannot_finish_success_or_partial() {
    let fixture = Fixture::new(2, false);
    fixture.register();
    for index in 0..2 {
        fixture.record_input(index, &fixture.frozen(index, &fixture.owner.owner_id));
    }
    let repo = StructureRunRepo::new(&fixture.connection);
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .is_err());
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Partial)
        .is_err());
    assert_eq!(
        repo.get(&fixture.owner.key).unwrap().unwrap().state,
        RunState::Running
    );
}

#[test]
fn an_input_subject_cannot_substitute_for_a_content_target() {
    let fixture = Fixture::new(1, false);
    fixture.register();
    fixture.record_input(0, &fixture.frozen(0, &fixture.owner.owner_id));
    let mut result = fixture.verified_target(fixture.full_range());
    result.target_id = fixture.definitions[0].input_subject_id.clone();
    let repo = StructureRunRepo::new(&fixture.connection);
    repo.record_target(&fixture.owner, &result).unwrap();
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .is_err());
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Partial)
        .is_err());
}

#[test]
fn absent_input_terminal_result_blocks_success_and_partial_even_with_complete_content() {
    let fixture = Fixture::new(1, true);
    fixture.register();
    fixture.record_content();
    let frozen = fixture.frozen(0, &fixture.owner.owner_id);
    fixture.prepare_input_terminal(0, &frozen);
    fixture.complete_input_state(0, &frozen);
    let repo = StructureRunRepo::new(&fixture.connection);
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .is_err());
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Partial)
        .is_err());
    assert!(StructureRunInputRepo::new(&fixture.connection)
        .find(
            &fixture.owner,
            &fixture.definitions[0].bootstrap.input.ticket_id
        )
        .unwrap()
        .is_none());
}

#[test]
fn unregistered_submitted_intake_cannot_disappear_from_successful_completion() {
    let fixture = Fixture::new(1, true);
    fixture.record_content();
    let repo = StructureRunRepo::new(&fixture.connection);
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .is_err());
    assert_eq!(
        repo.get(&fixture.owner.key).unwrap().unwrap().state,
        RunState::Running
    );
}

#[test]
fn partial_completion_requires_every_submitted_input_terminal_result() {
    let fixture = Fixture::new(2, true);
    fixture.register();
    fixture.record_input(0, &fixture.failed(0, TargetFailure::IoUnavailable));
    fixture.record_content();
    let repo = StructureRunRepo::new(&fixture.connection);
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Partial)
        .is_err());
    assert_eq!(
        repo.get(&fixture.owner.key).unwrap().unwrap().state,
        RunState::Running,
    );
}

#[test]
fn missing_explicit_content_target_is_rejected_with_terminal_bootstrap_results() {
    let fixture = Fixture::new(1, true);
    fixture.register();
    fixture.record_input(0, &fixture.failed(0, TargetFailure::IoUnavailable));
    let result = fixture.verified_target(ByteRange::new(0, 1).unwrap());
    let repo = StructureRunRepo::new(&fixture.connection);
    repo.record_target(&fixture.owner, &result).unwrap();
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Partial)
        .is_err());
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Failed)
        .is_err());
    assert_eq!(
        repo.get(&fixture.owner.key).unwrap().unwrap().state,
        RunState::Running
    );
}

#[test]
fn standard_activity_still_requires_its_own_target_result() {
    let fixture = Fixture::new(1, false);
    fixture.register();
    fixture.record_input(0, &fixture.frozen(0, &fixture.owner.owner_id));
    let first = fixture.standard(BTreeSet::new(), fixture.full_range());
    let second = fixture.standard(BTreeSet::new(), ByteRange::new(0, 1).unwrap());
    let repo = StructureRunRepo::new(&fixture.connection);
    repo.register_activities(&fixture.owner, &[first.clone(), second.clone()])
        .unwrap();
    complete_standard(&fixture, &first, true);
    complete_standard(&fixture, &second, false);
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .is_err());
    repo.record_target(
        &fixture.owner,
        &fixture.verified_target(ByteRange::new(0, 1).unwrap()),
    )
    .unwrap();
    repo.transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .unwrap();
}

#[test]
fn unfinished_standard_work_still_blocks_completion_after_bootstrap() {
    let fixture = Fixture::new(1, true);
    fixture.register();
    fixture.record_input(0, &fixture.frozen(0, &fixture.owner.owner_id));
    let standard = fixture.standard(BTreeSet::new(), fixture.full_range());
    let repo = StructureRunRepo::new(&fixture.connection);
    repo.register_activities(&fixture.owner, &[standard])
        .unwrap();
    fixture.record_content();
    assert!(repo
        .transition(&fixture.owner, RunState::Running, RunState::Succeeded)
        .is_err());
}

#[test]
fn cancelled_input_keeps_its_scope_and_degrades_independent_success_to_partial() {
    let fixture = Fixture::new(1, true);
    fixture.register();
    let cancelled = fixture.failed(
        0,
        TargetFailure::Cancelled {
            scope: CancellationScope::Source,
        },
    );
    fixture.record_input(0, &cancelled);
    fixture.record_content();
    let repo = StructureRunRepo::new(&fixture.connection);
    repo.transition(&fixture.owner, RunState::Running, RunState::Partial)
        .unwrap();
    let saved = StructureRunInputRepo::new(&fixture.connection)
        .find(
            &fixture.owner,
            &fixture.definitions[0].bootstrap.input.ticket_id,
        )
        .unwrap()
        .unwrap();
    assert_eq!(saved.result, cancelled);
    let activity = StructureActivityRepo::new(&fixture.connection)
        .get(
            &fixture.owner.key.case_id,
            &fixture.owner.activity_run_id().unwrap(),
            &fixture.definitions[0].key().unwrap(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(activity.state, ActivityState::Cancelled);
    assert_eq!(
        activity.failure,
        Some(TargetFailure::Cancelled {
            scope: CancellationScope::Source
        })
    );
}

#[test]
fn final_partial_state_target_and_event_are_atomic_with_input_aggregation() {
    let fixture = Fixture::new(1, true);
    fixture.register();
    fixture.record_input(0, &fixture.failed(0, TargetFailure::IoUnavailable));
    let repo = StructureRunRepo::new(&fixture.connection);
    let sequence = repo
        .get(&fixture.owner.key)
        .unwrap()
        .unwrap()
        .event_sequence;
    let mut connection =
        CaseWriteSession::open_existing(&fixture.root.path().join("app.db")).unwrap();
    let rolled_back = connection.with_immediate_tx(|transaction| {
        let pending = StructureRunRepo::new(transaction);
        pending.record_target_in_transaction(
            &fixture.owner,
            &fixture.verified_target(fixture.full_range()),
        )?;
        pending.transition_in_transaction(&fixture.owner, RunState::Running, RunState::Partial)?;
        Err::<(), _>(RunRepoError::Invalid("fixture rollback"))
    });
    assert!(matches!(
        rolled_back,
        Err(RunRepoError::Invalid("fixture rollback"))
    ));
    let saved = repo.get(&fixture.owner.key).unwrap().unwrap();
    assert_eq!(saved.state, RunState::Running);
    assert_eq!(saved.event_sequence, sequence);
    assert!(repo
        .get_target(
            &fixture.owner.key,
            &fixture.owner.attempt_id,
            &fixture.content_target.identity().unwrap(),
        )
        .unwrap()
        .is_none());
    assert!(repo
        .list_events(&fixture.owner.key, RunPageRequest::default())
        .unwrap()
        .entries
        .iter()
        .all(|event| !matches!(
            event.event,
            RunEvent::StateChanged {
                state: RunState::Partial
            }
        )));
}

#[test]
fn unknown_or_corrupted_bootstrap_subject_binding_fails_before_registration() {
    let fixture = Fixture::new(1, false);
    let mut invalid = fixture.definitions[0].clone();
    invalid.input_subject_id = fixture.content_target.identity().unwrap();
    let repo = StructureRunRepo::new(&fixture.connection);
    assert!(repo
        .register_bootstrap_activities(&fixture.owner, &[invalid])
        .is_err());
    assert_eq!(
        repo.get(&fixture.owner.key)
            .unwrap()
            .unwrap()
            .event_sequence,
        2
    );
    assert!(repo
        .list_activities(
            &fixture.owner.key,
            &fixture.owner.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap()
        .entries
        .is_empty());
}

fn interrupted_pending(fixture: &Fixture, claimed_owner: &str) -> domain::structure::RunOwner {
    fixture.register();
    fixture.start(&fixture.definitions[0].key().unwrap());
    let input = &fixture.definitions[0].bootstrap.input;
    assert!(StructureIntakeRepo::new(&fixture.connection)
        .claim(&input.case_id, &input.ticket_id, claimed_owner)
        .unwrap());
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.transition(&fixture.owner, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = domain::structure::RunOwner {
        key: fixture.owner.key.clone(),
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    runs.retry(&fixture.owner, RunState::Interrupted, &next)
        .unwrap();
    next
}

fn start_recovery(fixture: &Fixture, next: &domain::structure::RunOwner) {
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.transition(next, RunState::Queued, RunState::Running)
        .unwrap();
    runs.register_bootstrap_activities(next, &fixture.definitions)
        .unwrap();
    let work_key = fixture.definitions[0].key().unwrap();
    for (expected, state) in [
        (ActivityState::Pending, ActivityState::Ready),
        (ActivityState::Ready, ActivityState::Admitted),
        (ActivityState::Admitted, ActivityState::Running),
    ] {
        runs.transition_activity(
            next,
            RunActivityUpdate {
                work_key: &work_key,
                expected,
                next: state,
                receipt: None,
                failure: None,
            },
        )
        .unwrap();
    }
}

fn interrupted_unclaimed(fixture: &Fixture) -> domain::structure::RunOwner {
    fixture.register();
    fixture.start(&fixture.definitions[0].key().unwrap());
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.transition(&fixture.owner, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = domain::structure::RunOwner {
        key: fixture.owner.key.clone(),
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    runs.retry(&fixture.owner, RunState::Interrupted, &next)
        .unwrap();
    next
}

#[test]
fn unclaimed_retry_reserves_current_owner_before_a_delayed_previous_claim() {
    let fixture = Fixture::new(1, false);
    let next = interrupted_unclaimed(&fixture);
    let delayed = CaseWriteSession::open_existing(&fixture.root.path().join("app.db")).unwrap();
    let definition = &fixture.definitions[0];
    let input = &definition.bootstrap.input;
    let intakes = StructureIntakeRepo::new(&fixture.connection);
    let previous = StructureIntakeRepo::new(&delayed);
    assert!(previous
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap()
        .owner_id
        .is_none());
    assert!(matches!(
        intakes.recover_pending_for_run(&next, definition),
        Err(StructureIntakeError::LostOwner)
    ));
    assert!(previous
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap()
        .owner_id
        .is_none());
    start_recovery(&fixture, &next);
    assert!(!intakes.recover_pending_for_run(&next, definition).unwrap());
    let reserved = previous
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(reserved.owner_id.as_deref(), Some(next.owner_id.as_str()));
    assert!(!previous
        .claim(&input.case_id, &input.ticket_id, &fixture.owner.owner_id)
        .unwrap());
    assert!(matches!(
        previous.recover_pending_for_run(&fixture.owner, definition),
        Err(StructureIntakeError::LostOwner)
    ));
    assert!(matches!(
        previous.fail(
            &input.case_id,
            &input.ticket_id,
            &fixture.owner.owner_id,
            &TargetFailure::IoUnavailable,
        ),
        Err(StructureIntakeError::LostOwner)
    ));
    assert!(intakes
        .claim(&input.case_id, &input.ticket_id, &next.owner_id)
        .unwrap());
    assert!(!intakes.recover_pending_for_run(&next, definition).unwrap());
    assert_eq!(
        previous.find(&input.case_id, &input.ticket_id).unwrap(),
        Some(reserved)
    );
}

#[test]
fn concurrent_unclaimed_retry_and_previous_claim_preserve_the_current_owner() {
    let fixture = Fixture::new(1, false);
    let next = interrupted_unclaimed(&fixture);
    start_recovery(&fixture, &next);
    let path = fixture.root.path().join("app.db");
    let definition = &fixture.definitions[0];
    let input = &definition.bootstrap.input;
    let previous_owner = &fixture.owner.owner_id;
    let barrier = std::sync::Barrier::new(2);
    let (recovered, previously_claimed) = std::thread::scope(|scope| {
        let recovery = scope.spawn(|| {
            let connection = CaseWriteSession::open_existing(&path).unwrap();
            barrier.wait();
            StructureIntakeRepo::new(&connection)
                .recover_pending_for_run(&next, definition)
                .unwrap()
        });
        let previous = scope.spawn(|| {
            let connection = CaseWriteSession::open_existing(&path).unwrap();
            barrier.wait();
            StructureIntakeRepo::new(&connection)
                .claim(&input.case_id, &input.ticket_id, previous_owner)
                .unwrap()
        });
        (recovery.join().unwrap(), previous.join().unwrap())
    });
    assert_eq!(recovered, previously_claimed);
    let intakes = StructureIntakeRepo::new(&fixture.connection);
    let stored = intakes
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.owner_id.as_deref(), Some(next.owner_id.as_str()));
    assert!(!intakes
        .claim(&input.case_id, &input.ticket_id, previous_owner)
        .unwrap());
    assert!(!intakes.recover_pending_for_run(&next, definition).unwrap());
}

#[test]
fn pending_recovery_cas_uses_the_same_runs_old_activity_and_revokes_old_authority() {
    let fixture = Fixture::new(1, false);
    let next = interrupted_pending(&fixture, &fixture.owner.owner_id);
    start_recovery(&fixture, &next);
    let input = &fixture.definitions[0].bootstrap.input;
    let intakes = StructureIntakeRepo::new(&fixture.connection);
    assert!(intakes
        .recover_pending_for_run(&next, &fixture.definitions[0])
        .unwrap());
    assert!(!intakes
        .recover_pending_for_run(&next, &fixture.definitions[0])
        .unwrap());
    let stored = intakes
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.owner_id.as_deref(), Some(next.owner_id.as_str()));
    assert!(!intakes
        .claim(&input.case_id, &input.ticket_id, &fixture.owner.owner_id)
        .unwrap());
    assert!(matches!(
        intakes.fail(
            &input.case_id,
            &input.ticket_id,
            &fixture.owner.owner_id,
            &TargetFailure::IoUnavailable,
        ),
        Err(StructureIntakeError::LostOwner)
    ));
}

#[test]
fn recovery_requires_current_running_attempt_and_current_running_bootstrap_link() {
    let fixture = Fixture::new(1, false);
    let next = interrupted_pending(&fixture, &fixture.owner.owner_id);
    let intakes = StructureIntakeRepo::new(&fixture.connection);
    assert!(matches!(
        intakes.recover_pending_for_run(&next, &fixture.definitions[0]),
        Err(StructureIntakeError::LostOwner)
    ));
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    assert!(matches!(
        intakes.recover_pending_for_run(&next, &fixture.definitions[0]),
        Err(StructureIntakeError::LostOwner)
    ));
    runs.register_bootstrap_activities(&next, &fixture.definitions)
        .unwrap();
    assert!(matches!(
        intakes.recover_pending_for_run(&next, &fixture.definitions[0]),
        Err(StructureIntakeError::LostOwner)
    ));
    let input = &fixture.definitions[0].bootstrap.input;
    assert_eq!(
        intakes
            .find(&input.case_id, &input.ticket_id)
            .unwrap()
            .unwrap()
            .owner_id
            .as_deref(),
        Some(fixture.owner.owner_id.as_str())
    );
}

#[test]
fn unrelated_ticket_owner_has_no_recovery_authorization_from_an_old_activity_link() {
    let fixture = Fixture::new(1, false);
    let next = interrupted_pending(&fixture, "an-unrelated-intake-owner");
    start_recovery(&fixture, &next);
    assert!(matches!(
        StructureIntakeRepo::new(&fixture.connection)
            .recover_pending_for_run(&next, &fixture.definitions[0]),
        Err(StructureIntakeError::LostOwner)
    ));
}

#[test]
fn another_run_cannot_take_a_pending_ticket_from_an_interrupted_run() {
    let fixture = Fixture::new(1, false);
    let _retry = interrupted_pending(&fixture, &fixture.owner.owner_id);
    let runs = StructureRunRepo::new(&fixture.connection);
    let mut registration = runs.get(&fixture.owner.key).unwrap().unwrap().registration;
    registration.owner = domain::structure::RunOwner {
        key: domain::structure::RunKey {
            case_id: fixture.owner.key.case_id.clone(),
            run_id: uuid::Uuid::new_v4().to_string(),
        },
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    registration.client_request_key = uuid::Uuid::new_v4().to_string();
    runs.create(&registration).unwrap();
    runs.transition(&registration.owner, RunState::Queued, RunState::Running)
        .unwrap();
    runs.register_bootstrap_activities(&registration.owner, &fixture.definitions)
        .unwrap();
    let work_key = fixture.definitions[0].key().unwrap();
    for (expected, next) in [
        (ActivityState::Pending, ActivityState::Ready),
        (ActivityState::Ready, ActivityState::Admitted),
        (ActivityState::Admitted, ActivityState::Running),
    ] {
        runs.transition_activity(
            &registration.owner,
            RunActivityUpdate {
                work_key: &work_key,
                expected,
                next,
                receipt: None,
                failure: None,
            },
        )
        .unwrap();
    }
    assert!(matches!(
        StructureIntakeRepo::new(&fixture.connection)
            .recover_pending_for_run(&registration.owner, &fixture.definitions[0]),
        Err(StructureIntakeError::LostOwner)
    ));
}

#[test]
fn concurrent_recovery_connections_perform_only_one_owner_transfer() {
    let fixture = Fixture::new(1, false);
    let next = interrupted_pending(&fixture, &fixture.owner.owner_id);
    start_recovery(&fixture, &next);
    let barrier = std::sync::Barrier::new(2);
    let path = fixture.root.path().join("app.db");
    let outcomes = std::thread::scope(|scope| {
        let handles = (0..2)
            .map(|_| {
                let barrier = &barrier;
                let next = &next;
                let path = &path;
                let definition = &fixture.definitions[0];
                scope.spawn(move || {
                    let connection = CaseWriteSession::open_existing(path).unwrap();
                    barrier.wait();
                    StructureIntakeRepo::new(&connection)
                        .recover_pending_for_run(next, definition)
                        .unwrap()
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(outcomes.into_iter().filter(|changed| *changed).count(), 1);
}
