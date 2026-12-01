use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity_digest, ActivityState, ByteCoverage, ByteRange, CapabilityKind,
    OrderingRequirement, RunKey, RunOwner, RunRequestEnvelope, RunState, TargetCoverage,
    TargetFailure, TargetResult, TargetSelector, TargetStatus, WorkIdentity,
};
use persistence_sqlite::{
    open_in_memory,
    repositories::{
        structure_activity_repo::ActivityRecord,
        structure_run_repo::{
            RunActivityRegistration, RunActivityUpdate, RunRegistration, RunRepoError,
            StructureRunRepo,
        },
    },
    runner,
};
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use serde_json::json;

fn target(view: &str) -> TargetSelector {
    TargetSelector::Block {
        view_id: view.into(),
        range: ByteRange::new(0, 4).unwrap(),
    }
}

fn setup(selected: &[TargetSelector]) -> (Connection, RunOwner) {
    let connection = open_in_memory().unwrap();
    runner::run_all(&connection).unwrap();
    connection
        .execute("INSERT INTO cases(id,name) VALUES('case','completion')", [])
        .unwrap();
    let owner = RunOwner {
        key: RunKey {
            case_id: "case".into(),
            run_id: "run".into(),
        },
        attempt_id: "attempt".into(),
        owner_id: "owner".into(),
    };
    let payload = json!({"caseId":"case","targets":selected,"goals":["inventory"]});
    let registration = RunRegistration {
        owner: owner.clone(),
        client_request_key: "submission".into(),
        request: RunRequestEnvelope::from_json(
            "structure-submission-v1",
            canonical_identity_digest("completion-request", &payload).unwrap(),
            &payload.to_string(),
        )
        .unwrap(),
        engine_version: "runtime".into(),
        policy_version: "policy".into(),
        job_id: None,
    };
    let repository = StructureRunRepo::new(&connection);
    repository.create(&registration).unwrap();
    repository
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    (connection, owner)
}

fn coverage(verified: bool) -> TargetCoverage {
    let range = ByteRange::new(0, 4).unwrap();
    TargetCoverage::Bytes(ByteCoverage {
        target_size: 4,
        requested: vec![range],
        verified: if verified { vec![range] } else { vec![] },
        native_holes: vec![],
        unknown: if verified { vec![] } else { vec![range] },
        unreadable: vec![],
    })
}

fn result(selector: &TargetSelector, verified: bool) -> TargetResult {
    TargetResult {
        target_id: selector.identity().unwrap(),
        status: if verified {
            TargetStatus::Verified
        } else {
            TargetStatus::Failed
        },
        required_capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
        coverage: coverage(verified),
        evidence_ids: if verified {
            BTreeSet::from(["persisted-range-receipt".into()])
        } else {
            BTreeSet::new()
        },
        error: (!verified).then_some(TargetFailure::IoUnavailable),
    }
}

fn failed_activity(connection: &Connection, owner: &RunOwner, selector: &TargetSelector) {
    let work = WorkIdentity {
        operation_id: "verify-range".into(),
        adapter_id: "registered-source".into(),
        adapter_version: "1".into(),
        goal_id: "inventory".into(),
        input_capability_versions: BTreeSet::from(["capture@1".into()]),
        selector_sha256: canonical_identity_digest("target-selector-v1", selector).unwrap(),
        version_witness_sha256: "a".repeat(64),
        scope_witness_sha256: "b".repeat(64),
        ordering: OrderingRequirement::Unordered,
        policy_version: "1".into(),
    };
    let definition = json!({
        "work": work,
        "target": selector,
        "dependencies": [],
        "stage": "source_freeze",
        "scopeId": "scope",
        "requiredCapabilities": ["block_range"],
        "requestedCoverage": coverage(false),
        "parameters": null,
    });
    let registration = RunActivityRegistration {
        activity: ActivityRecord {
            case_id: owner.key.case_id.clone(),
            run_id: owner.activity_run_id().unwrap(),
            work_key: work.key().unwrap(),
            attempt_id: owner.attempt_id.clone(),
            owner_id: owner.owner_id.clone(),
            definition_sha256: canonical_identity_digest(
                "structure-activity-definition-v1",
                &definition,
            )
            .unwrap(),
            input_capability_ids: work.input_capability_versions,
            target_id: selector.identity().unwrap(),
            state: ActivityState::Pending,
            output_receipt: None,
            failure: None,
        },
        definition,
        dependencies: BTreeSet::new(),
    };
    let repository = StructureRunRepo::new(connection);
    repository
        .register_activities(owner, std::slice::from_ref(&registration))
        .unwrap();
    repository
        .transition_activity(
            owner,
            RunActivityUpdate {
                work_key: &registration.activity.work_key,
                expected: ActivityState::Pending,
                next: ActivityState::Failed,
                receipt: None,
                failure: Some(&TargetFailure::IoUnavailable),
            },
        )
        .unwrap();
}

#[test]
fn failed_automatic_inventory_is_included_with_a_verified_explicit_target() {
    let explicit = target("explicit");
    let automatic = target("automatic");
    let (connection, owner) = setup(std::slice::from_ref(&explicit));
    failed_activity(&connection, &owner, &automatic);
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&explicit, true))
        .unwrap();
    repository
        .record_target(&owner, &result(&automatic, false))
        .unwrap();
    assert!(repository
        .transition(&owner, RunState::Running, RunState::Succeeded)
        .is_err());
    repository
        .transition(&owner, RunState::Running, RunState::Partial)
        .unwrap();
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Partial
    );
}

#[test]
fn verified_automatic_inventory_is_included_with_a_failed_explicit_target() {
    let explicit = target("explicit");
    let automatic = target("automatic");
    let (connection, owner) = setup(std::slice::from_ref(&explicit));
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&explicit, false))
        .unwrap();
    repository
        .record_target(&owner, &result(&automatic, true))
        .unwrap();
    assert!(repository
        .transition(&owner, RunState::Running, RunState::Failed)
        .is_err());
    repository
        .transition(&owner, RunState::Running, RunState::Partial)
        .unwrap();
}

#[test]
fn verified_explicit_and_automatic_targets_complete_together() {
    let explicit = target("explicit");
    let automatic = target("automatic");
    let (connection, owner) = setup(std::slice::from_ref(&explicit));
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&explicit, true))
        .unwrap();
    repository
        .record_target(&owner, &result(&automatic, true))
        .unwrap();
    repository
        .transition(&owner, RunState::Running, RunState::Succeeded)
        .unwrap();
}

#[test]
fn an_automatic_result_cannot_replace_a_missing_explicit_target_with_the_same_count() {
    let explicit = target("explicit");
    let automatic = target("automatic");
    for (verified, next) in [(true, RunState::Succeeded), (false, RunState::Failed)] {
        let (connection, owner) = setup(std::slice::from_ref(&explicit));
        let repository = StructureRunRepo::new(&connection);
        repository
            .record_target(&owner, &result(&automatic, verified))
            .unwrap();
        assert!(matches!(
            repository.transition(&owner, RunState::Running, next),
            Err(RunRepoError::Invalid(
                "selected target has no persisted result"
            ))
        ));
    }
}

#[test]
fn partial_completion_requires_every_explicit_target() {
    let selected = [target("first"), target("second")];
    let (connection, owner) = setup(&selected);
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&selected[0], true))
        .unwrap();
    repository
        .record_target(&owner, &result(&target("automatic"), false))
        .unwrap();
    assert!(matches!(
        repository.transition(&owner, RunState::Running, RunState::Partial),
        Err(RunRepoError::Invalid(
            "selected target has no persisted result"
        ))
    ));
}

#[test]
fn omitting_a_registered_automatic_target_cannot_produce_success() {
    let explicit = target("explicit");
    let automatic = target("automatic");
    let (connection, owner) = setup(std::slice::from_ref(&explicit));
    failed_activity(&connection, &owner, &automatic);
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&explicit, true))
        .unwrap();
    assert!(matches!(
        repository.transition(&owner, RunState::Running, RunState::Succeeded),
        Err(RunRepoError::Invalid(
            "registered activity has no persisted result"
        ))
    ));
    repository
        .record_target(&owner, &result(&automatic, false))
        .unwrap();
    repository
        .transition(&owner, RunState::Running, RunState::Partial)
        .unwrap();
}

#[test]
fn automatic_inventory_results_can_finish_a_request_without_explicit_targets() {
    for verified in [false, true] {
        let (connection, owner) = setup(&[]);
        let repository = StructureRunRepo::new(&connection);
        repository
            .record_target(&owner, &result(&target("automatic"), verified))
            .unwrap();
        repository
            .transition(
                &owner,
                RunState::Running,
                if verified {
                    RunState::Succeeded
                } else {
                    RunState::Failed
                },
            )
            .unwrap();
    }
}

#[test]
fn rejected_completion_does_not_commit_new_results_or_events() {
    let selected = [target("first"), target("second")];
    let (connection, owner) = setup(&selected);
    let repository = StructureRunRepo::new(&connection);
    let before = repository.get(&owner.key).unwrap().unwrap();
    {
        let transaction =
            Transaction::new_unchecked(&connection, TransactionBehavior::Immediate).unwrap();
        let pending = StructureRunRepo::new(&transaction);
        pending
            .record_target_in_transaction(&owner, &result(&selected[0], true))
            .unwrap();
        pending
            .record_target_in_transaction(&owner, &result(&target("automatic"), true))
            .unwrap();
        assert!(pending
            .transition_in_transaction(&owner, RunState::Running, RunState::Succeeded)
            .is_err());
    }
    assert_eq!(repository.get(&owner.key).unwrap().unwrap(), before);
    let count: u64 = connection
        .query_row(
            "SELECT COUNT(*) FROM structure_run_targets WHERE case_id=?1 AND run_id=?2",
            params![owner.key.case_id, owner.key.run_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn a_previous_attempt_result_cannot_supply_a_missing_current_target() {
    let explicit = target("explicit");
    let (connection, owner) = setup(std::slice::from_ref(&explicit));
    let repository = StructureRunRepo::new(&connection);
    repository
        .record_target(&owner, &result(&explicit, true))
        .unwrap();
    repository
        .transition(&owner, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = RunOwner {
        attempt_id: "retry".into(),
        owner_id: "retry-owner".into(),
        ..owner.clone()
    };
    repository
        .retry(&owner, RunState::Interrupted, &next)
        .unwrap();
    repository
        .transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    repository
        .record_target(&next, &result(&target("automatic"), true))
        .unwrap();
    assert!(matches!(
        repository.transition(&next, RunState::Running, RunState::Succeeded),
        Err(RunRepoError::Invalid(
            "selected target has no persisted result"
        ))
    ));
}
