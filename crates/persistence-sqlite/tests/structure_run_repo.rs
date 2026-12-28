use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Barrier},
    time::Duration,
};

use domain::structure::{
    canonical_identity_digest, ActivityState, ByteCoverage, ByteRange, CapabilityKind,
    EvidenceRequirement, OrderingRequirement, RunKey, RunOwner, RunRequestEnvelope, RunState,
    TargetCoverage, TargetFailure, TargetResult, TargetSelector, TargetStatus, WorkIdentity,
};
use persistence_sqlite::{
    repositories::{
        ActivityRecord, RunActivityRegistration, RunActivityUpdate, RunCheckpoint, RunEvent,
        RunPageCursor, RunPageRequest, RunRegistration, RunRepoError, StructureActivityRepo,
        StructureRunRepo,
    },
    test_fixtures::{
        attempt_storage_corruption, case_run_event_count, delete_run_case, insert_case,
        insert_import_job, registered_run_count, repeat_run_schema_migrations, run_schema_status,
        set_submission_busy_timeout, RunStorageCorruption,
    },
    CaseWriteAccess, CaseWriteSession,
};
use serde_json::json;

#[path = "support/structure_run_query_efficiency.rs"]
mod query_efficiency;

fn setup() -> CaseWriteSession {
    let conn = CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    register_cases(&conn);
    conn
}

fn register_cases(conn: &(impl CaseWriteAccess + ?Sized)) {
    insert_case(conn, "case-a", "A").unwrap();
    insert_case(conn, "case-b", "B").unwrap();
}

fn registration() -> RunRegistration {
    let submission = domain::structure::StructureSubmission {
        case_id: "case-a".into(),
        inputs: vec![domain::structure::StructureInputRef::Registered {
            capture: domain::structure::SourceCaptureRef::new(
                domain::structure::SourceRevisionRef {
                    case_id: "case-a".into(),
                    source_id: "source-a".into(),
                    revision: 1,
                },
                domain::structure::AcquisitionId::new("capture-a").unwrap(),
            )
            .unwrap(),
        }],
        targets: vec![],
        version_selection: domain::structure::VersionSelection::Current,
        goals: [domain::structure::StructureGoal::Inventory]
            .into_iter()
            .collect(),
        analysis_profiles: BTreeSet::new(),
        adapter_hints: BTreeSet::new(),
        import_options: None,
        resource_policy: domain::structure::StructureResourcePolicy {
            bytes: 1024 * 1024,
            readers: 1,
            handles: 2,
            cpu: 1,
            io_domains: 1,
            priority: domain::structure::ReadPriority::Normal,
            deadline_unix_ms: None,
            active_work_items: 16,
            page_rows: 16,
            page_bytes: 4096,
        },
    };
    RunRegistration {
        owner: RunOwner {
            key: RunKey {
                case_id: "case-a".into(),
                run_id: "run-a".into(),
            },
            attempt_id: "attempt-a".into(),
            owner_id: "owner-a".into(),
        },
        client_request_key: "submission-a".into(),
        request: RunRequestEnvelope::from_json(
            "structure-submission-v1",
            submission.fingerprint().unwrap(),
            &serde_json::to_string(&submission).unwrap(),
        )
        .unwrap(),
        engine_version: "runtime-v1".into(),
        policy_version: "policy-v1".into(),
        job_id: None,
    }
}

fn running(conn: &impl CaseWriteAccess) -> RunOwner {
    let registration = registration();
    let repo = StructureRunRepo::new(conn);
    repo.create(&registration).unwrap();
    repo.transition(&registration.owner, RunState::Queued, RunState::Running)
        .unwrap();
    registration.owner
}

#[test]
fn retry_input_query_selects_only_target_ancestors_and_repeated_work_members_are_idempotent() {
    use persistence_sqlite::repositories::{
        RunAttemptSelection, RunControlError, StructureRunControlRepo,
    };

    let mut conn = setup();
    let owner = running(&conn);
    let mut parent = activity(&owner, "parent", BTreeSet::new());
    let mut selected = activity(
        &owner,
        "selected",
        BTreeSet::from([parent.activity.work_key.clone()]),
    );
    let mut independent = activity(&owner, "independent", BTreeSet::new());
    for (registration, source) in [
        (&mut parent, "source-a"),
        (&mut selected, "source-b"),
        (&mut independent, "independent-source"),
    ] {
        registration.definition["parameters"]["source"] = json!({
            "caseId": owner.key.case_id,
            "sourceId": source,
            "revision": 1,
        });
        registration.activity.definition_sha256 =
            canonical_identity_digest("structure-activity-definition-v1", &registration.definition)
                .unwrap();
    }
    let runs = StructureRunRepo::new(&conn);
    let selected_id = selected.activity.target_id.clone();
    let independent_id = independent.activity.target_id.clone();
    runs.register_activities(&owner, &[parent.clone(), selected.clone(), independent])
        .unwrap();
    assert_eq!(
        runs.target_input_sources(
            &owner,
            &BTreeSet::from([selected_id.clone(), independent_id.clone()]),
        )
        .unwrap(),
        std::collections::BTreeMap::from([
            (
                selected_id,
                BTreeSet::from(["source-a".into(), "source-b".into()])
            ),
            (
                independent_id,
                BTreeSet::from(["independent-source".into()])
            ),
        ])
    );
    let controls = StructureRunControlRepo::new(&conn);
    controls
        .record_attempt_selection(
            &owner,
            &RunAttemptSelection {
                target_ids: BTreeSet::from([selected.activity.target_id]),
                input_source_ids: BTreeSet::from(["source-a".into()]),
                work_keys: BTreeSet::new(),
            },
        )
        .unwrap();
    let keys = BTreeSet::from([parent.activity.work_key, selected.activity.work_key]);
    conn.with_immediate_tx(|transaction| -> Result<(), RunControlError> {
        let controls = StructureRunControlRepo::new(transaction);
        controls.record_work_members_in_transaction(&owner, &keys)?;
        controls.record_work_members_in_transaction(&owner, &keys)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        StructureRunControlRepo::new(&conn)
            .attempt_selection(&owner)
            .unwrap()
            .unwrap()
            .work_keys,
        keys
    );
}

fn activity(
    owner: &RunOwner,
    view: &str,
    dependencies: BTreeSet<String>,
) -> RunActivityRegistration {
    let target = TargetSelector::Block {
        view_id: view.into(),
        range: ByteRange::new(0, 4096).unwrap(),
    };
    let work = WorkIdentity {
        operation_id: "verify-registered-range".into(),
        adapter_id: "registered-range".into(),
        adapter_version: "1".into(),
        goal_id: "range-read".into(),
        input_capability_versions: BTreeSet::from([format!("{view}-capability@1")]),
        selector_sha256: canonical_identity_digest("target-selector-v1", &target).unwrap(),
        version_witness_sha256: "a".repeat(64),
        scope_witness_sha256: "b".repeat(64),
        ordering: OrderingRequirement::Unordered,
        policy_version: "policy-v1".into(),
    };
    let definition = json!({
        "work": work,
        "stage": "read_verification",
        "subject": {"kind": "target", "selector": target},
        "scopeId": "approved-scope-a",
        "requiredCapabilities": ["block_range"],
        "requestedCoverage": requested_coverage(),
        "dependencies": dependencies,
        "parameters": {"viewId": view},
    });
    RunActivityRegistration {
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
            target_id: target.identity().unwrap(),
            state: ActivityState::Pending,
            output_receipt: None,
            failure: None,
        },
        definition,
        dependencies,
    }
}

fn requested_coverage() -> TargetCoverage {
    TargetCoverage::Bytes(ByteCoverage {
        target_size: 4096,
        requested: vec![ByteRange::new(0, 4096).unwrap()],
        verified: vec![],
        native_holes: vec![],
        unknown: vec![ByteRange::new(0, 4096).unwrap()],
        unreadable: vec![],
    })
}

fn missing_target(id: &str) -> TargetResult {
    TargetResult {
        target_id: id.into(),
        status: TargetStatus::NeedsEvidence,
        required_capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
        coverage: requested_coverage(),
        evidence_ids: BTreeSet::new(),
        error: Some(TargetFailure::MissingEvidence {
            requirement: EvidenceRequirement::ReferencedContent,
        }),
    }
}

fn disk_case() -> (tempfile::TempDir, PathBuf) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/structure-run-ledger");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("case-")
        .tempdir_in(root)
        .unwrap();
    let path = directory.path().join("app.db");
    let conn = CaseWriteSession::open_or_create(&path).unwrap();
    conn.run_migrations().unwrap();
    register_cases(&conn);
    (directory, path)
}

#[test]
fn production_runner_installs_run_schema_and_repeats_without_changes() {
    let conn = setup();
    assert_eq!(repeat_run_schema_migrations(&conn).unwrap(), 0);
    let status = run_schema_status(&conn).unwrap();
    assert!(
        status.missing_tables.is_empty(),
        "{:?}",
        status.missing_tables
    );
    assert_eq!(status.foreign_key_violations, 0);
}

#[test]
fn submission_idempotency_returns_original_owner_and_rejects_changed_content() {
    let conn = setup();
    let repo = StructureRunRepo::new(&conn);
    let original = registration();
    let first = repo.create(&original).unwrap();
    assert!(first.created);
    assert_eq!(first.run.event_sequence, 1);
    let mut contender = original.clone();
    contender.owner.key.run_id = "different-run".into();
    contender.owner.attempt_id = "different-attempt".into();
    contender.owner.owner_id = "different-owner".into();
    let repeated = repo.create(&contender).unwrap();
    assert!(!repeated.created);
    assert_eq!(repeated.run, first.run);
    contender.request.payload["extra"] = true.into();
    assert!(matches!(
        repo.create(&contender),
        Err(RunRepoError::Conflict("client_request_key"))
    ));
    let mut conflicting_id = original.clone();
    conflicting_id.client_request_key = "another-submission".into();
    assert!(matches!(
        repo.create(&conflicting_id),
        Err(RunRepoError::Conflict("run_id"))
    ));
    assert_eq!(repo.get(&original.owner.key).unwrap(), Some(first.run));
}

#[test]
fn cross_case_requests_and_job_bindings_are_rejected() {
    let conn = setup();
    let repo = StructureRunRepo::new(&conn);
    let mut invalid = registration();
    invalid.owner.key.case_id = "case-b".into();
    assert!(repo.create(&invalid).is_err());
    let original = registration();
    repo.create(&original).unwrap();
    let mut other = original.clone();
    other.owner.key.case_id = "case-b".into();
    other.request.payload["caseId"] = "case-b".into();
    other.request.payload["inputs"][0]["capture"]["source"]["caseId"] = "case-b".into();
    other.request.request_sha256 =
        serde_json::from_value::<domain::structure::StructureSubmission>(
            other.request.payload.clone(),
        )
        .unwrap()
        .fingerprint()
        .unwrap();
    repo.create(&other).unwrap();
    assert_ne!(
        repo.get(&original.owner.key).unwrap().unwrap().key(),
        repo.get(&other.owner.key).unwrap().unwrap().key(),
    );
    insert_import_job(&conn, "case-b", "job-b").unwrap();
    let mut wrong_job = original;
    wrong_job.owner.key.run_id = "run-with-job".into();
    wrong_job.client_request_key = "job-submission".into();
    wrong_job.job_id = Some("job-b".into());
    assert!(matches!(
        repo.create(&wrong_job),
        Err(RunRepoError::Invalid(_))
    ));
}

#[test]
fn state_updates_check_owner_and_cannot_complete_without_target_evidence() {
    let conn = setup();
    let owner = running(&conn);
    let repo = StructureRunRepo::new(&conn);
    let mut contender = owner.clone();
    contender.owner_id = "other-process".into();
    assert!(matches!(
        repo.transition(&contender, RunState::Running, RunState::Failed),
        Err(RunRepoError::LostOwner)
    ));
    assert!(repo
        .transition(&owner, RunState::Running, RunState::Succeeded)
        .is_err());
    assert!(repo
        .transition(&owner, RunState::Running, RunState::Partial)
        .is_err());
    repo.record_target(&owner, &missing_target("target-a"))
        .unwrap();
    repo.transition(&owner, RunState::Running, RunState::Failed)
        .unwrap();
    let record = repo.get(&owner.key).unwrap().unwrap();
    assert_eq!(record.state, RunState::Failed);
    assert_eq!(record.event_sequence, 4);
    assert_eq!(
        repo.get_attempt(&owner.key, &owner.attempt_id)
            .unwrap()
            .unwrap()
            .state,
        RunState::Failed
    );
    assert!(repo
        .record_target(&owner, &missing_target("late-target"))
        .is_err());
}

#[test]
fn interrupted_owner_remains_historical_and_retry_creates_an_independent_attempt() {
    let conn = setup();
    let owner = running(&conn);
    let repo = StructureRunRepo::new(&conn);
    let registration = activity(&owner, "view-a", BTreeSet::new());
    repo.register_activities(&owner, std::slice::from_ref(&registration))
        .unwrap();
    let checkpoint = RunCheckpoint {
        checkpoint_id: "page-1".into(),
        payload: json!({"nextInode": 128}),
    };
    repo.save_checkpoint(&owner, &registration.activity.work_key, &checkpoint)
        .unwrap();
    repo.transition(&owner, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = RunOwner {
        attempt_id: "attempt-b".into(),
        owner_id: "owner-b".into(),
        ..owner.clone()
    };
    let attempt = repo.retry(&owner, RunState::Interrupted, &next).unwrap();
    assert_eq!(attempt.number, 2);
    assert_eq!(
        repo.retry(&owner, RunState::Interrupted, &next).unwrap(),
        attempt
    );
    assert_eq!(
        repo.find_owner_by_activity_run_id("case-a", &owner.activity_run_id().unwrap())
            .unwrap(),
        Some(owner.clone())
    );
    assert_eq!(
        repo.find_owner_by_activity_run_id("case-a", &next.activity_run_id().unwrap())
            .unwrap(),
        Some(next.clone())
    );
    assert!(repo
        .find_owner_by_activity_run_id("case-b", &owner.activity_run_id().unwrap())
        .unwrap()
        .is_none());
    assert!(repo
        .record_target(&owner, &missing_target("old-owner"))
        .is_err());
    repo.transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    let retry_activity = activity(&next, "view-a", BTreeSet::new());
    repo.register_activities(&next, &[retry_activity]).unwrap();
    let history = repo
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(history.entries[0].checkpoint, Some(checkpoint));
    let current = repo
        .list_activities(&next.key, &next.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(current.entries[0].checkpoint.is_none());
    assert_eq!(
        current.entries[0].registration.activity.state,
        ActivityState::Pending
    );
}

#[test]
fn target_keyset_pages_use_a_fixed_event_high_water_and_bound_cursors() {
    let conn = setup();
    let owner = running(&conn);
    let repo = StructureRunRepo::new(&conn);
    for id in ["target-a", "target-b", "target-c"] {
        repo.record_target(&owner, &missing_target(id)).unwrap();
    }
    let first = repo
        .list_targets(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                limit: 1,
                ..RunPageRequest::default()
            },
        )
        .unwrap();
    assert_eq!(first.entries[0].target_id, "target-a");
    let fixed_high_water = first.high_water;
    repo.record_target(&owner, &missing_target("target-d"))
        .unwrap();
    let second = repo
        .list_targets(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                limit: 1,
                cursor: first.next_cursor.clone(),
                ..RunPageRequest::default()
            },
        )
        .unwrap();
    assert_eq!(second.high_water, fixed_high_water);
    assert_eq!(second.entries[0].target_id, "target-b");
    let third = repo
        .list_targets(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                cursor: second.next_cursor,
                ..RunPageRequest::default()
            },
        )
        .unwrap();
    assert_eq!(
        third
            .entries
            .iter()
            .map(|target| target.target_id.as_str())
            .collect::<Vec<_>>(),
        ["target-c"]
    );
    assert!(third.next_cursor.is_none());
    assert!(matches!(
        repo.list_events(
            &owner.key,
            RunPageRequest {
                cursor: first.next_cursor.clone(),
                ..RunPageRequest::default()
            }
        ),
        Err(RunRepoError::InvalidCursor)
    ));
    assert!(repo
        .list_targets(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                max_bytes: 1,
                ..RunPageRequest::default()
            }
        )
        .is_err());
    let encoded = serde_json::to_string(&first.next_cursor).unwrap();
    let restored: Option<RunPageCursor> = serde_json::from_str(&encoded).unwrap();
    assert_eq!(first.next_cursor, restored);
}

#[test]
fn target_identity_replay_is_idempotent_and_changed_result_is_rejected() {
    let conn = setup();
    let owner = running(&conn);
    let repo = StructureRunRepo::new(&conn);
    let target = missing_target("target-a");
    assert!(repo.record_target(&owner, &target).unwrap());
    let sequence = repo.get(&owner.key).unwrap().unwrap().event_sequence;
    assert!(!repo.record_target(&owner, &target).unwrap());
    let mut changed = target.clone();
    changed.error = Some(TargetFailure::MissingEvidence {
        requirement: EvidenceRequirement::Member,
    });
    assert!(matches!(
        repo.record_target(&owner, &changed),
        Err(RunRepoError::Conflict("target_id"))
    ));
    assert_eq!(
        repo.get(&owner.key).unwrap().unwrap().event_sequence,
        sequence
    );
    assert_eq!(
        repo.get_target(&owner.key, &owner.attempt_id, "target-a")
            .unwrap(),
        Some(target)
    );
}

#[test]
fn activity_definitions_are_bound_to_work_inputs_and_dependencies() {
    let conn = setup();
    let owner = running(&conn);
    let repo = StructureRunRepo::new(&conn);
    let parent = activity(&owner, "parent-view", BTreeSet::new());
    let child = activity(
        &owner,
        "child-view",
        BTreeSet::from([parent.activity.work_key.clone()]),
    );
    assert_eq!(
        repo.register_activities(&owner, &[child.clone(), parent.clone()])
            .unwrap(),
        2
    );
    let sequence = repo.get(&owner.key).unwrap().unwrap().event_sequence;
    assert_eq!(
        repo.register_activities(&owner, &[child.clone(), parent.clone()])
            .unwrap(),
        0
    );
    assert_eq!(
        repo.get(&owner.key).unwrap().unwrap().event_sequence,
        sequence
    );
    assert_eq!(
        repo.dependencies(&owner.key, &child.activity.work_key)
            .unwrap(),
        child.dependencies
    );
    let mut changed = child.clone();
    changed.definition["parameters"]["mode"] = "changed".into();
    assert!(repo.register_activities(&owner, &[changed]).is_err());
    let mut wrong_owner = child;
    wrong_owner.activity.owner_id = "unregistered-owner".into();
    assert!(repo.register_activities(&owner, &[wrong_owner]).is_err());
    assert_eq!(
        repo.list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
            .unwrap()
            .entries
            .len(),
        2
    );
}

#[test]
fn missing_dependencies_and_cycles_leave_no_partial_registration_or_events() {
    let conn = setup();
    let owner = running(&conn);
    let repo = StructureRunRepo::new(&conn);
    let missing = activity(
        &owner,
        "missing-view",
        BTreeSet::from(["unknown-work".into()]),
    );
    assert!(repo.register_activities(&owner, &[missing]).is_err());
    assert_eq!(repo.get(&owner.key).unwrap().unwrap().event_sequence, 2);
    let mut left = activity(&owner, "left-view", BTreeSet::new());
    let mut right = activity(
        &owner,
        "right-view",
        BTreeSet::from([left.activity.work_key.clone()]),
    );
    left.dependencies.insert(right.activity.work_key.clone());
    for entry in [&mut left, &mut right] {
        entry.definition["dependencies"] = serde_json::to_value(&entry.dependencies).unwrap();
        entry.activity.definition_sha256 =
            canonical_identity_digest("structure-activity-definition-v1", &entry.definition)
                .unwrap();
    }
    assert!(matches!(
        repo.register_activities(&owner, &[left, right]),
        Err(RunRepoError::DependencyCycle)
    ));
    assert!(repo
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .is_empty());
    assert_eq!(repo.get(&owner.key).unwrap().unwrap().event_sequence, 2);
}

#[test]
fn transaction_completion_rolls_state_and_event_back_together() {
    let mut conn = setup();
    let owner = running(&conn);
    let repo = StructureRunRepo::new(&conn);
    let activity = activity(&owner, "view-a", BTreeSet::new());
    repo.register_activities(&owner, std::slice::from_ref(&activity))
        .unwrap();
    let update = RunActivityUpdate {
        work_key: &activity.activity.work_key,
        expected: ActivityState::Pending,
        next: ActivityState::Ready,
        receipt: None,
        failure: None,
    };
    assert!(repo
        .transition_activity_in_transaction(&owner, update)
        .is_err());
    let target = missing_target("target-a");
    assert!(repo.record_target_in_transaction(&owner, &target).is_err());
    assert!(repo
        .transition_in_transaction(&owner, RunState::Running, RunState::Failed)
        .is_err());
    let sequence = repo.get(&owner.key).unwrap().unwrap().event_sequence;
    let rollback = conn.with_immediate_tx(|transaction| -> Result<(), RunRepoError> {
        let completion = StructureRunRepo::new(transaction);
        completion.transition_activity_in_transaction(&owner, update)?;
        completion.record_target_in_transaction(&owner, &target)?;
        completion.transition_in_transaction(&owner, RunState::Running, RunState::Failed)?;
        assert_eq!(completion.get(&owner.key)?.unwrap().state, RunState::Failed);
        Err(RunRepoError::Invalid("fixture rollback"))
    });
    assert!(matches!(
        rollback,
        Err(RunRepoError::Invalid("fixture rollback"))
    ));
    let repo = StructureRunRepo::new(&conn);
    assert_eq!(
        repo.get(&owner.key).unwrap().unwrap().event_sequence,
        sequence
    );
    assert!(repo
        .get_target(&owner.key, &owner.attempt_id, "target-a")
        .unwrap()
        .is_none());
    assert_eq!(
        repo.get(&owner.key).unwrap().unwrap().state,
        RunState::Running
    );
    assert_eq!(
        repo.get_attempt(&owner.key, &owner.attempt_id)
            .unwrap()
            .unwrap()
            .state,
        RunState::Running
    );
    assert_eq!(
        StructureActivityRepo::new(&conn)
            .get(
                &owner.key.case_id,
                &owner.activity_run_id().unwrap(),
                &activity.activity.work_key
            )
            .unwrap()
            .unwrap()
            .state,
        ActivityState::Pending
    );
    repo.transition_activity(&owner, update).unwrap();
    let events = repo
        .list_events(&owner.key, RunPageRequest::default())
        .unwrap();
    assert!(matches!(
        &events.entries.last().unwrap().event,
        RunEvent::ActivityStateChanged {
            state: ActivityState::Ready,
            receipt: None,
            failure: None,
            ..
        }
    ));
    conn.with_immediate_tx(|transaction| -> Result<(), RunRepoError> {
        let completion = StructureRunRepo::new(transaction);
        completion.record_target_in_transaction(&owner, &target)?;
        completion.transition_in_transaction(&owner, RunState::Running, RunState::Failed)?;
        Ok(())
    })
    .unwrap();
    let repo = StructureRunRepo::new(&conn);
    assert_eq!(
        repo.get_target(&owner.key, &owner.attempt_id, "target-a")
            .unwrap(),
        Some(target)
    );
    assert_eq!(
        repo.get(&owner.key).unwrap().unwrap().state,
        RunState::Failed
    );
}

#[test]
fn activity_pagination_preserves_state_and_checkpoint_at_the_original_query_version() {
    let conn = setup();
    let owner = running(&conn);
    let repo = StructureRunRepo::new(&conn);
    let first_activity = activity(&owner, "view-a", BTreeSet::new());
    let second_activity = activity(&owner, "view-b", BTreeSet::new());
    repo.register_activities(&owner, &[first_activity, second_activity.clone()])
        .unwrap();
    let first = repo
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                limit: 1,
                ..RunPageRequest::default()
            },
        )
        .unwrap();
    repo.transition_activity(
        &owner,
        RunActivityUpdate {
            work_key: &second_activity.activity.work_key,
            expected: ActivityState::Pending,
            next: ActivityState::Ready,
            receipt: None,
            failure: None,
        },
    )
    .unwrap();
    repo.save_checkpoint(
        &owner,
        &second_activity.activity.work_key,
        &RunCheckpoint {
            checkpoint_id: "page-a".into(),
            payload: json!({"page": 1}),
        },
    )
    .unwrap();
    let second = repo
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                cursor: first.next_cursor,
                ..RunPageRequest::default()
            },
        )
        .unwrap();
    assert_eq!(second.high_water, first.high_water);
    assert_eq!(
        second.entries[0].registration.activity.state,
        ActivityState::Pending
    );
    assert!(second.entries[0].checkpoint.is_none());
    let current = repo
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(
        current.entries[1].registration.activity.state,
        ActivityState::Ready
    );
    assert_eq!(
        current.entries[1]
            .checkpoint
            .as_ref()
            .unwrap()
            .checkpoint_id,
        "page-a"
    );
}

#[test]
fn checkpoints_reject_identity_reuse_with_other_contents_and_preserve_latest_page() {
    let conn = setup();
    let owner = running(&conn);
    let repo = StructureRunRepo::new(&conn);
    let activity = activity(&owner, "view-a", BTreeSet::new());
    repo.register_activities(&owner, std::slice::from_ref(&activity))
        .unwrap();
    let checkpoint = RunCheckpoint {
        checkpoint_id: "page-a".into(),
        payload: json!({"cursor": "inode-128"}),
    };
    assert!(repo
        .save_checkpoint(&owner, &activity.activity.work_key, &checkpoint)
        .unwrap());
    assert!(!repo
        .save_checkpoint(&owner, &activity.activity.work_key, &checkpoint)
        .unwrap());
    let changed = RunCheckpoint {
        payload: json!({"cursor": "inode-256"}),
        ..checkpoint.clone()
    };
    assert!(matches!(
        repo.save_checkpoint(&owner, &activity.activity.work_key, &changed),
        Err(RunRepoError::Conflict("checkpoint_id"))
    ));
    let second = RunCheckpoint {
        checkpoint_id: "page-b".into(),
        ..changed
    };
    repo.save_checkpoint(&owner, &activity.activity.work_key, &second)
        .unwrap();
    assert_eq!(
        repo.latest_checkpoint(&owner.key, &owner.attempt_id, &activity.activity.work_key)
            .unwrap(),
        Some(second)
    );
}

#[test]
fn dispatch_commits_once_and_preserves_every_remaining_state_event() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use ActivityState::{Admitted, Pending, Ready, Running};
    for prior in 0..3 {
        let mut conn = setup();
        let owner = running(&conn);
        let repo = StructureRunRepo::new(&conn);
        let entry = activity(&owner, "dispatch", BTreeSet::new());
        repo.register_activities(&owner, std::slice::from_ref(&entry))
            .unwrap();
        let key = &entry.activity.work_key;
        let states = [Pending, Ready, Admitted, Running];
        for pair in states[..=prior].windows(2) {
            repo.transition_activity(
                &owner,
                RunActivityUpdate {
                    work_key: key,
                    expected: pair[0],
                    next: pair[1],
                    receipt: None,
                    failure: None,
                },
            )
            .unwrap();
        }
        let count = Arc::new(AtomicUsize::default());
        persistence_sqlite::test_fixtures::observe_commits(&mut conn, count.clone()).unwrap();
        let repo = StructureRunRepo::new(&conn);
        repo.start_activity(&owner, key, states[prior]).unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(repo.start_activity(&owner, key, states[prior]).is_err());
        let events = repo
            .list_events(&owner.key, RunPageRequest::default())
            .unwrap();
        let observed = events
            .entries
            .iter()
            .filter_map(|entry| match &entry.event {
                RunEvent::ActivityStateChanged {
                    work_key, state, ..
                } if work_key == key => Some(*state),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(observed, states[1..]);
    }
}

#[test]
fn dependencies_block_readiness_until_the_required_activity_has_completed() {
    let conn = setup();
    let owner = running(&conn);
    let repo = StructureRunRepo::new(&conn);
    let parent = activity(&owner, "parent-view", BTreeSet::new());
    let child = activity(
        &owner,
        "child-view",
        BTreeSet::from([parent.activity.work_key.clone()]),
    );
    repo.register_activities(&owner, &[parent, child.clone()])
        .unwrap();
    let before = repo.get(&owner.key).unwrap().unwrap().event_sequence;
    assert!(matches!(
        repo.start_activity(&owner, &child.activity.work_key, ActivityState::Pending),
        Err(RunRepoError::Invalid(_))
    ));
    assert_eq!(
        repo.get(&owner.key).unwrap().unwrap().event_sequence,
        before
    );
    assert!(matches!(
        repo.transition_activity(
            &owner,
            RunActivityUpdate {
                work_key: &child.activity.work_key,
                expected: ActivityState::Pending,
                next: ActivityState::Ready,
                receipt: None,
                failure: None,
            }
        ),
        Err(RunRepoError::Invalid(_))
    ));
    let failure = TargetFailure::RequiredDependencyFailed;
    repo.transition_activity(
        &owner,
        RunActivityUpdate {
            work_key: &child.activity.work_key,
            expected: ActivityState::Pending,
            next: ActivityState::Blocked,
            receipt: None,
            failure: Some(&failure),
        },
    )
    .unwrap();
}

#[test]
fn recovery_query_reads_persisted_requests_after_reopen_and_uses_case_keysets() {
    let (_directory, path) = disk_case();
    let owner = {
        let conn = CaseWriteSession::open_existing(&path).unwrap();
        running(&conn)
    };
    let conn = CaseWriteSession::open_existing(&path).unwrap();
    let repo = StructureRunRepo::new(&conn);
    let recovered = repo.list_recoverable_runs("case-a", None, 1).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].registration.owner, owner);
    assert!(repo
        .list_recoverable_runs("case-a", Some(&owner.key.run_id), 1)
        .unwrap()
        .is_empty());
    assert!(repo
        .list_recoverable_runs("case-b", None, 1)
        .unwrap()
        .is_empty());
    assert!(repo.list_recoverable_runs("case-a", None, 129).is_err());
}

#[test]
fn busy_database_preserves_the_running_state_and_does_not_report_success() {
    let (_directory, path) = disk_case();
    let mut conn = CaseWriteSession::open_existing(&path).unwrap();
    let owner = running(&conn);
    let blocked = CaseWriteSession::open_existing(&path).unwrap();
    set_submission_busy_timeout(&blocked, Duration::ZERO).unwrap();
    let rollback = conn.with_immediate_tx(|_transaction| -> Result<(), RunRepoError> {
        let result =
            StructureRunRepo::new(&blocked).transition(&owner, RunState::Running, RunState::Failed);
        assert!(
            matches!(&result, Err(RunRepoError::Database(error)) if error.code() == Some("DB_BUSY"))
        );
        Err(RunRepoError::Invalid("fixture rollback"))
    });
    assert!(matches!(
        rollback,
        Err(RunRepoError::Invalid("fixture rollback"))
    ));
    let stored = StructureRunRepo::new(&blocked)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    assert_eq!(stored.state, RunState::Running);
    assert_eq!(stored.event_sequence, 2);
}

#[test]
fn competing_submitters_share_one_run_and_keep_the_winning_attempt_owner() {
    let (_directory, path) = disk_case();
    let barrier = Arc::new(Barrier::new(2));
    let threads = (0..2)
        .map(|number| {
            let barrier = barrier.clone();
            let path = path.clone();
            std::thread::spawn(move || {
                let conn = CaseWriteSession::open_existing(&path).unwrap();
                set_submission_busy_timeout(&conn, Duration::from_secs(5)).unwrap();
                let mut registration = registration();
                registration.owner.key.run_id = format!("run-{number}");
                registration.owner.attempt_id = format!("attempt-{number}");
                registration.owner.owner_id = format!("owner-{number}");
                barrier.wait();
                StructureRunRepo::new(&conn).create(&registration).unwrap()
            })
        })
        .collect::<Vec<_>>();
    let results = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(results.iter().filter(|result| result.created).count(), 1);
    assert_eq!(results[0].run, results[1].run);
    let conn = CaseWriteSession::open_existing(&path).unwrap();
    assert_eq!(registered_run_count(&conn).unwrap(), 1);
}

#[test]
fn storage_constraints_protect_request_owner_results_and_case_cascade() {
    let conn = setup();
    let owner = running(&conn);
    let repo = StructureRunRepo::new(&conn);
    repo.record_target(&owner, &missing_target("target-a"))
        .unwrap();
    for corruption in [
        RunStorageCorruption::RequestDigest,
        RunStorageCorruption::RunOwner,
        RunStorageCorruption::AttemptOwner,
        RunStorageCorruption::TargetResult,
        RunStorageCorruption::EventPayload,
        RunStorageCorruption::NegativeEventSequence,
        RunStorageCorruption::OversizedEventSequence,
    ] {
        assert!(
            attempt_storage_corruption(&conn, corruption).is_err(),
            "{corruption:?}"
        );
    }
    delete_run_case(&conn, &owner.key.case_id).unwrap();
    assert!(repo.get(&owner.key).unwrap().is_none());
    assert_eq!(case_run_event_count(&conn, &owner.key.case_id).unwrap(), 0);
}
