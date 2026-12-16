#[path = "support/structure_terminal_capabilities.rs"]
mod capabilities;
#[path = "support/structure_runtime_fixture.rs"]
mod fixture;

use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

use domain::structure::{
    ActivityState, ByteRange, CancellationScope, ResourceKind, RunOwner, RunState, StructureGoal,
    StructureGoalFailure, StructureRequest, StructureSubmission, TargetFailure, TargetSelector,
    TargetStatus,
};
use persistence_sqlite::{
    repositories::{JobRepo, RunEvent, RunPageRequest, StructureRunRepo},
    test_fixtures as storage,
};
use structure_runtime::runs::execute_and_publish;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::structure_runtime::registered_source_seed;
use structure_runtime::structure_runtime::source_scope_id;

use fixture::Fixture;

fn range_request(fixture: &Fixture) -> StructureRequest {
    let capture = fixture.source(
        "terminal-input",
        b"registered evidence before the first proof",
    );
    let mut request = fixture.request(vec![capture.clone()]);
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    request.targets = vec![TargetSelector::Block {
        view_id: seed.capability.view_id,
        range: ByteRange::new(0, 16).unwrap(),
    }];
    request.goals = [StructureGoal::RangeRead, StructureGoal::DeepVerify].into();
    request.resource_policy.active_work_items = 1;
    request
}

fn submit(fixture: &Fixture, request: &StructureRequest) -> (RunOwner, domain::JobId) {
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "structure_run")
        .unwrap();
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(request).unwrap(),
        "terminal-without-proof",
        Some(job.0.clone()),
    )
    .unwrap();
    assert_eq!(creation.run.state, RunState::Queued);
    (creation.run.registration.owner, job)
}

fn execute(fixture: &mut Fixture, owner: &RunOwner, cancel: &Arc<AtomicBool>) -> RunState {
    execute_and_publish(
        StructureRunExecution {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel,
            capabilities: &capabilities::Capabilities,
        },
        None,
        || {},
    )
    .expect("receipt-independent terminal accounting must complete normally")
}

fn assert_no_content(fixture: &Fixture) {
    assert_eq!(
        storage::stored_receipt_counts(&fixture.connection).unwrap(),
        (0, 0)
    );
    assert_eq!(storage::receipt_count(&fixture.connection).unwrap(), 0);
    assert_eq!(
        storage::completed_activity_count(&fixture.connection).unwrap(),
        0
    );
    assert_eq!(
        storage::canonical_fact_count(&fixture.connection).unwrap(),
        0
    );
    let lineage = storage::canonical_lineage_snapshot(&fixture.connection).unwrap();
    assert!(lineage.versions.is_empty());
    assert!(lineage.groups.is_empty());
    assert!(lineage.supports.is_empty());
    assert!(lineage.heads.is_empty());
    assert_eq!(
        storage::lineage_publication_counts(&fixture.connection).unwrap(),
        (0, 0)
    );
}

fn assert_terminal(
    fixture: &Fixture,
    owner: &RunOwner,
    job: &domain::JobId,
    state: RunState,
    failure: &TargetFailure,
) {
    let repository = StructureRunRepo::new(&fixture.connection);
    let run = repository.get(&owner.key).unwrap().unwrap();
    assert_eq!(run.state, state);
    assert_eq!(run.registration.owner, *owner);
    let attempt = repository
        .get_attempt(&owner.key, &owner.attempt_id)
        .unwrap()
        .unwrap();
    assert_eq!(attempt.state, state);
    assert_eq!(attempt.owner, *owner);
    let activities = repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(activities.next_cursor.is_none());
    assert_eq!(activities.entries.len(), 1);
    let definition: structure_runtime::ActivityDefinition =
        serde_json::from_value(activities.entries[0].registration.definition.clone()).unwrap();
    let activity = &activities.entries[0].registration.activity;
    assert_eq!(activity.work_key, definition.key().unwrap());
    assert_eq!(activity.target_id, definition.subject.identity().unwrap());
    assert_eq!(
        activity.definition_sha256,
        definition.definition_digest().unwrap()
    );
    assert_eq!(
        activity.state,
        if state == RunState::Cancelled {
            ActivityState::Cancelled
        } else {
            ActivityState::Failed
        }
    );
    assert_eq!(activity.failure.as_ref(), Some(failure));
    assert!(activity.output_receipt.is_none());
    assert!(activities.entries[0]
        .checkpoint
        .as_ref()
        .is_none_or(|checkpoint| checkpoint.checkpoint_id.starts_with("window:")));
    let targets = repository
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(targets.next_cursor.is_none());
    assert_eq!(targets.entries.len(), 1);
    let target = &targets.entries[0];
    assert_eq!(
        target.status,
        if state == RunState::Cancelled {
            TargetStatus::Cancelled
        } else {
            TargetStatus::Failed
        }
    );
    assert_eq!(target.error.as_ref(), Some(failure));
    assert_eq!(target.target_id, activity.target_id);
    assert!(target.evidence_ids.is_empty());
    assert!(!target.coverage.has_proven_portion().unwrap());
    let goals = repository
        .goal_results(&owner.key, &owner.attempt_id)
        .unwrap();
    assert_eq!(goals.len(), 2);
    for goal in goals {
        assert_eq!(goal.consumer_id, target.target_id);
        assert_eq!(goal.status, target.status);
        assert_eq!(
            goal.error,
            Some(StructureGoalFailure::Target {
                failure: failure.clone()
            })
        );
        assert!(goal.work_keys.is_empty());
        assert!(goal.evidence_ids.is_empty());
    }
    let events = repository
        .list_events(&owner.key, RunPageRequest::default())
        .unwrap();
    assert!(events.next_cursor.is_none());
    assert!(events.entries.iter().any(|entry| entry.event
        == RunEvent::StateChanged {
            state: RunState::Running
        }));
    assert!(!events.entries.iter().any(|entry| entry.event
        == RunEvent::StateChanged {
            state: RunState::Interrupted
        }));
    let saved = JobRepo::new(&fixture.connection)
        .find_by_id(job)
        .unwrap()
        .unwrap();
    assert_eq!(
        saved.status,
        if state == RunState::Cancelled {
            "cancelled"
        } else {
            "failed"
        }
    );
    assert_eq!(
        saved.detail,
        if state == RunState::Cancelled {
            "Structure run cancelled"
        } else {
            "Structure run failed"
        }
    );
    assert_eq!(saved.failed_count, u32::from(state != RunState::Cancelled));
    assert_eq!((saved.warning_count, saved.skipped_count), (0, 0));
    assert!(!saved.partial);
    assert!(saved.finished_at.is_some());
    assert!(!fixture.connection.in_transaction());
    assert_no_content(fixture);
}

fn before_first_proof(
    fixture: &Fixture,
    owner: &RunOwner,
    action: impl Fn() + Send + 'static,
) -> Arc<AtomicUsize> {
    let database = fixture.root.path().join("app.db");
    let owner = owner.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&calls);
    storage::before_selected_probe_open(
        &fixture.connection,
        &domain::DataSourceId("terminal-input".into()),
        move || {
            let reader = persistence_sqlite::CaseReadSession::open(&database).unwrap();
            assert_eq!(
                StructureRunRepo::new(&reader)
                    .get(&owner.key)
                    .unwrap()
                    .unwrap()
                    .state,
                RunState::Running
            );
            assert_eq!(storage::stored_receipt_counts(&reader).unwrap(), (0, 0));
            observed.fetch_add(1, Ordering::AcqRel);
            action();
        },
    )
    .unwrap();
    calls
}

#[test]
fn all_byte_limited_activities_finish_failed_with_original_target_goals_and_job() {
    let mut fixture = Fixture::new();
    let mut request = range_request(&fixture);
    request.resource_policy.bytes = 1024 * 1024;
    request.resource_policy.page_bytes = 64 * 1024;
    let (owner, job) = submit(&fixture, &request);
    assert_eq!(
        execute(&mut fixture, &owner, &Arc::new(AtomicBool::new(false))),
        RunState::Failed
    );
    let activity = StructureRunRepo::new(&fixture.connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .remove(0)
        .registration
        .activity;
    let failure = activity.failure.unwrap();
    assert!(
        matches!(failure, TargetFailure::ResourceLimit { resource: ResourceKind::Bytes, required, limit } if required > limit && limit == request.resource_policy.bytes)
    );
    assert_terminal(&fixture, &owner, &job, RunState::Failed, &failure);
}

#[test]
fn all_io_failures_after_running_finish_failed_with_original_target_goals_and_job() {
    let mut fixture = Fixture::new();
    let request = range_request(&fixture);
    let (owner, job) = submit(&fixture, &request);
    let path = fixture.root.path().join("terminal-input.raw");
    let calls = before_first_proof(&fixture, &owner, move || {
        std::fs::remove_file(&path).unwrap()
    });
    assert_eq!(
        execute(&mut fixture, &owner, &Arc::new(AtomicBool::new(false))),
        RunState::Failed
    );
    assert_eq!(calls.load(Ordering::Acquire), 1);
    assert_terminal(
        &fixture,
        &owner,
        &job,
        RunState::Failed,
        &TargetFailure::IoUnavailable,
    );
}

#[test]
fn cancellation_after_running_before_first_proof_finishes_cancelled_with_run_scope() {
    let mut fixture = Fixture::new();
    let request = range_request(&fixture);
    let (owner, job) = submit(&fixture, &request);
    let cancel = Arc::new(AtomicBool::new(false));
    let trigger = Arc::clone(&cancel);
    let calls = before_first_proof(&fixture, &owner, move || {
        trigger.store(true, Ordering::Release)
    });
    assert_eq!(execute(&mut fixture, &owner, &cancel), RunState::Cancelled);
    assert_eq!(calls.load(Ordering::Acquire), 1);
    assert_terminal(
        &fixture,
        &owner,
        &job,
        RunState::Cancelled,
        &TargetFailure::Cancelled {
            scope: CancellationScope::Run,
        },
    );
}
