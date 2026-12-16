use crate::tests::fixture;

use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
};

use domain::structure::{
    canonical_identity_digest, ActivityState, ByteCoverage, ByteRange, CapabilityKind,
    OrderingRequirement, RunKey, RunOwner, RunRequestEnvelope, RunState, StructureRequest,
    StructureStage, StructureSubmission, TargetCoverage, TargetSelector, WorkIdentity,
};
use persistence_sqlite::repositories::RunBindingProgress;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::RunRegistration;
use persistence_sqlite::repositories::RunRepoError;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::repositories::MAX_DEPENDENCIES;
use persistence_sqlite::repositories::MAX_RECORD_BYTES;
use persistence_sqlite::repositories::MAX_REGISTRATION_BATCH;
use persistence_sqlite::repositories::MAX_REGISTRATION_BYTES;
use persistence_sqlite::repositories::MAX_REGISTRATION_DEPENDENCIES;

use super::{register, ActivityDag, RuntimeError, RuntimeStart};
use crate::structure_runtime::{
    registered_registry, source_scope_id, ActivityDefinition, ActivitySubject,
};
use fixture::Fixture;

fn running(fixture: &mut Fixture) -> (StructureRequest, RunOwner) {
    let capture = fixture.source("registration-source", &[7; 1024]);
    let mut request = fixture.request(vec![capture]);
    request.resource_policy.active_work_items = 1024;
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let creation = StructureRunRepo::new(&fixture.connection)
        .create(&RunRegistration {
            owner: RunOwner {
                key: RunKey {
                    case_id: fixture.case_id.0.clone(),
                    run_id: "registration-run".into(),
                },
                attempt_id: "registration-attempt".into(),
                owner_id: "registration-owner".into(),
            },
            client_request_key: "storage-registration".into(),
            request: RunRequestEnvelope::from_json(
                "structure-submission-v1",
                submission.fingerprint().unwrap(),
                &serde_json::to_string(&submission).unwrap(),
            )
            .unwrap(),
            engine_version: "structure-runtime/3".into(),
            policy_version: "structure-production/1".into(),
            job_id: None,
        })
        .unwrap();
    let owner = creation.run.registration.owner;
    StructureRunRepo::new(&fixture.connection)
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    (request, owner)
}

fn definition(
    request: &StructureRequest,
    ordinal: u64,
    dependencies: BTreeSet<String>,
    parameter_bytes: usize,
) -> ActivityDefinition {
    let range = ByteRange::new(ordinal, 1).unwrap();
    let target = TargetSelector::Block {
        view_id: "registration-view".into(),
        range,
    };
    ActivityDefinition {
        work: WorkIdentity {
            operation_id: "register-definition".into(),
            adapter_id: "storage-registration".into(),
            adapter_version: "1".into(),
            goal_id: "inventory".into(),
            input_capability_versions: BTreeSet::from(["registration-source@1".into()]),
            selector_sha256: canonical_identity_digest("target-selector-v1", &target).unwrap(),
            version_witness_sha256: "a".repeat(64),
            scope_witness_sha256: "b".repeat(64),
            ordering: OrderingRequirement::Unordered,
            policy_version: "1".into(),
        },
        stage: StructureStage::ReadVerification,
        subject: ActivitySubject::Target { selector: target },
        scope_id: source_scope_id(request).unwrap(),
        required_capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
        requested_coverage: Some(TargetCoverage::Bytes(ByteCoverage {
            target_size: 1024,
            requested: vec![range],
            verified: vec![],
            native_holes: vec![],
            unknown: vec![range],
            unreadable: vec![],
        })),
        dependencies,
        parameters: serde_json::json!({"storedParameter": "x".repeat(parameter_bytes)}),
    }
}

fn persist(
    fixture: &mut Fixture,
    request: &StructureRequest,
    owner: &RunOwner,
    dag: &ActivityDag,
    keys: &BTreeSet<String>,
    binding: Option<&(String, String, String, RunBindingProgress)>,
) -> Result<(), RuntimeError> {
    let registry = registered_registry().unwrap();
    let activity_run_id = owner.activity_run_id().unwrap();
    register(
        &mut RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request,
            registry: &registry,
            owner,
            submission: &StructureSubmission::from_registered(request).unwrap(),
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        &activity_run_id,
        dag,
        keys,
        binding,
    )
    .map(|_| ())
}

fn count_commits(fixture: &mut Fixture) -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let observed = count.clone();
    persistence_sqlite::test_fixtures::observe_commits(&mut fixture.connection, observed).unwrap();
    count
}

#[test]
fn a_dependency_chain_crosses_registration_batches_in_one_commit() {
    let mut fixture = Fixture::new();
    let (request, owner) = running(&mut fixture);
    let mut definitions = Vec::new();
    let mut dependencies = BTreeSet::new();
    for ordinal in 0..MAX_REGISTRATION_BATCH as u64 + 2 {
        let activity = definition(&request, ordinal, dependencies, 0);
        dependencies = BTreeSet::from([activity.key().unwrap()]);
        definitions.push(activity);
    }
    let mut dag = ActivityDag::new(1024, 4096).unwrap();
    let keys = dag.insert_batch(definitions.clone()).unwrap();
    let commits = count_commits(&mut fixture);
    persist(&mut fixture, &request, &owner, &dag, &keys, None).unwrap();
    assert_eq!(commits.load(Ordering::SeqCst), 1);
    let sequence = {
        let repository = StructureRunRepo::new(&fixture.connection);
        let events = repository
            .list_events(
                &owner.key,
                RunPageRequest {
                    limit: 512,
                    ..RunPageRequest::default()
                },
            )
            .unwrap();
        let mut registered = BTreeSet::new();
        for event in events.entries {
            if let persistence_sqlite::repositories::RunEvent::ActivityRegistered { work_key } =
                event.event
            {
                assert!(repository
                    .dependencies(&owner.key, &work_key)
                    .unwrap()
                    .is_subset(&registered));
                registered.insert(work_key);
            }
        }
        assert_eq!(registered, keys);
        assert!(!fixture.connection.in_transaction());
        repository.get(&owner.key).unwrap().unwrap().event_sequence
    };
    persist(&mut fixture, &request, &owner, &dag, &keys, None).unwrap();
    let repository = StructureRunRepo::new(&fixture.connection);
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().event_sequence,
        sequence
    );
    let count: usize =
        persistence_sqlite::test_fixtures::run_activity_link_count(&fixture.connection, &owner)
            .unwrap();
    assert_eq!(count, definitions.len());
}

#[test]
fn definition_bytes_split_batches_within_one_registration_commit() {
    let mut fixture = Fixture::new();
    let (request, owner) = running(&mut fixture);
    let definitions = (0..20)
        .map(|ordinal| definition(&request, ordinal, BTreeSet::new(), 220 * 1024))
        .collect::<Vec<_>>();
    let sizes = definitions
        .iter()
        .map(|activity| serde_json::to_vec(activity).unwrap().len())
        .collect::<Vec<_>>();
    assert!(sizes.iter().all(|bytes| *bytes <= MAX_RECORD_BYTES));
    assert!(sizes.iter().sum::<usize>() > MAX_REGISTRATION_BYTES);
    assert!(definitions.len() < MAX_REGISTRATION_BATCH);
    let mut dag = ActivityDag::new(1024, 4096).unwrap();
    let keys = dag.insert_batch(definitions).unwrap();
    let commits = count_commits(&mut fixture);
    persist(&mut fixture, &request, &owner, &dag, &keys, None).unwrap();
    assert_eq!(commits.load(Ordering::SeqCst), 1);
    let page = StructureRunRepo::new(&fixture.connection)
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                max_bytes: 4 * 1024 * 1024,
                ..RunPageRequest::default()
            },
        )
        .unwrap();
    assert!(page
        .entries
        .iter()
        .all(|entry| entry.registration.activity.state == ActivityState::Pending));
    assert!(page.next_cursor.is_some());
}

#[test]
fn dependency_budget_batches_children_with_original_parents_in_one_commit() {
    let mut fixture = Fixture::new();
    let (request, owner) = running(&mut fixture);
    let mut dag = ActivityDag::new(1024, 4096).unwrap();
    let parents = dag
        .insert_batch(
            (0..16)
                .map(|ordinal| definition(&request, ordinal, BTreeSet::new(), 0))
                .collect(),
        )
        .unwrap();
    persist(&mut fixture, &request, &owner, &dag, &parents, None).unwrap();
    let children = dag
        .insert_batch(
            (16..96)
                .map(|ordinal| definition(&request, ordinal, parents.clone(), 0))
                .collect(),
        )
        .unwrap();
    assert!(children.len() < MAX_REGISTRATION_BATCH);
    assert!(children.len() * parents.len() > MAX_REGISTRATION_DEPENDENCIES);
    let commits = count_commits(&mut fixture);
    persist(&mut fixture, &request, &owner, &dag, &children, None).unwrap();
    assert_eq!(commits.load(Ordering::SeqCst), 1);
    let repository = StructureRunRepo::new(&fixture.connection);
    for child in &children {
        assert_eq!(repository.dependencies(&owner.key, child).unwrap(), parents);
    }
    let links: usize =
        persistence_sqlite::test_fixtures::run_activity_link_count(&fixture.connection, &owner)
            .unwrap();
    assert_eq!(links, parents.len() + children.len());
}

#[test]
fn exactly_the_registration_row_limit_uses_one_transaction() {
    let mut fixture = Fixture::new();
    let (request, owner) = running(&mut fixture);
    let mut dag = ActivityDag::new(1024, 4096).unwrap();
    let keys = dag
        .insert_batch(
            (0..MAX_REGISTRATION_BATCH as u64)
                .map(|ordinal| definition(&request, ordinal, BTreeSet::new(), 0))
                .collect(),
        )
        .unwrap();
    let commits = count_commits(&mut fixture);
    persist(&mut fixture, &request, &owner, &dag, &keys, None).unwrap();
    assert_eq!(commits.load(Ordering::SeqCst), 1);
    let page = StructureRunRepo::new(&fixture.connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(page.entries.len(), MAX_REGISTRATION_BATCH);
    assert!(page.next_cursor.is_none());
}

#[test]
fn an_oversized_definition_is_rejected_before_any_registration_is_committed() {
    let mut fixture = Fixture::new();
    let (request, owner) = running(&mut fixture);
    let mut definitions = (0..MAX_REGISTRATION_BATCH as u64 + 1)
        .map(|ordinal| definition(&request, ordinal, BTreeSet::new(), 0))
        .collect::<Vec<_>>();
    definitions.push(definition(&request, 500, BTreeSet::new(), MAX_RECORD_BYTES));
    let mut dag = ActivityDag::new(1024, 4096).unwrap();
    let keys = dag.insert_batch(definitions).unwrap();
    let before = StructureRunRepo::new(&fixture.connection)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    let commits = count_commits(&mut fixture);
    assert!(matches!(
        persist(&mut fixture, &request, &owner, &dag, &keys, None),
        Err(RuntimeError::RunStorage(RunRepoError::Limit(
            "record bytes"
        )))
    ));
    assert_eq!(commits.load(Ordering::SeqCst), 0);
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap(),
        before
    );
}

#[test]
fn a_definition_above_the_dependency_limit_cannot_commit_a_partial_prefix() {
    let mut fixture = Fixture::new();
    let (request, owner) = running(&mut fixture);
    let mut dag = ActivityDag::new(1024, 4096).unwrap();
    let parents = dag
        .insert_batch(
            (0..MAX_DEPENDENCIES as u64 + 1)
                .map(|ordinal| definition(&request, ordinal, BTreeSet::new(), 0))
                .collect(),
        )
        .unwrap();
    let children = dag
        .insert_batch(vec![definition(&request, 800, parents.clone(), 0)])
        .unwrap();
    let keys = parents.union(&children).cloned().collect();
    let commits = count_commits(&mut fixture);
    assert!(matches!(
        persist(&mut fixture, &request, &owner, &dag, &keys, None),
        Err(RuntimeError::RunStorage(RunRepoError::Limit(
            "activity dependencies"
        )))
    ));
    assert_eq!(commits.load(Ordering::SeqCst), 0);
}

#[test]
fn a_parent_missing_from_the_current_attempt_is_not_silently_accepted() {
    let mut fixture = Fixture::new();
    let (request, owner) = running(&mut fixture);
    let mut dag = ActivityDag::new(1024, 4096).unwrap();
    let parents = dag
        .insert_batch(vec![definition(&request, 0, BTreeSet::new(), 0)])
        .unwrap();
    let children = dag
        .insert_batch(vec![definition(&request, 1, parents, 0)])
        .unwrap();
    let before = StructureRunRepo::new(&fixture.connection)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    assert!(matches!(
        persist(&mut fixture, &request, &owner, &dag, &children, None),
        Err(RuntimeError::RunStorage(RunRepoError::NotFound))
    ));
    let repository = StructureRunRepo::new(&fixture.connection);
    assert_eq!(repository.get(&owner.key).unwrap().unwrap(), before);
    assert!(repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .is_empty());
}

#[test]
fn binding_progress_failure_reverts_every_registration_batch_and_work_member() {
    use persistence_sqlite::repositories::RunAttemptSelection;
    use persistence_sqlite::repositories::StructureRunControlRepo;

    let mut fixture = Fixture::new();
    let (request, owner) = running(&mut fixture);
    let capture = &request.source_scope[0];
    StructureRunControlRepo::new(&fixture.connection)
        .record_attempt_selection(
            &owner,
            &RunAttemptSelection {
                target_ids: BTreeSet::from([domain::structure::canonical_identity(
                    "source-capture-v1",
                    capture,
                )
                .unwrap()]),
                input_source_ids: BTreeSet::from([capture.source.source_id.clone()]),
                work_keys: BTreeSet::new(),
            },
        )
        .unwrap();
    let mut dag = ActivityDag::new(1024, 4096).unwrap();
    let keys = dag
        .insert_batch(
            (0..MAX_REGISTRATION_BATCH as u64 + 2)
                .map(|ordinal| definition(&request, ordinal, BTreeSet::new(), 0))
                .collect(),
        )
        .unwrap();
    let progress = RunBindingProgress {
        next_position: keys.len() as u32,
        complete: true,
    };
    let binding = (
        "storage-registration".into(),
        "register-definition".into(),
        "registration-source@1".into(),
        progress,
    );
    let before = StructureRunRepo::new(&fixture.connection)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    persistence_sqlite::test_fixtures::set_runtime_fault(
        &fixture.connection,
        persistence_sqlite::test_fixtures::RuntimeFault::BindingProgressWrite,
        true,
    )
    .unwrap();
    let commits = count_commits(&mut fixture);
    let error = persist(&mut fixture, &request, &owner, &dag, &keys, Some(&binding)).unwrap_err();
    let RuntimeError::RunStorage(RunRepoError::Database(error)) = error else {
        panic!("the binding insert must report its actual constraint error");
    };
    assert!(persistence_sqlite::test_fixtures::is_constraint_failure(
        &error
    ));
    assert!(error.to_string().contains("binding progress rejected"));
    assert_eq!(commits.load(Ordering::SeqCst), 0);
    assert!(!fixture.connection.in_transaction());
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap(),
        before,
    );
    let rows = persistence_sqlite::test_fixtures::runtime_rows(&fixture.connection).unwrap();
    assert_eq!(
        (
            rows.activities,
            rows.definitions,
            rows.activity_links,
            rows.bindings
        ),
        (0, 0, 0, 0)
    );
    assert!(StructureRunControlRepo::new(&fixture.connection)
        .attempt_selection(&owner)
        .unwrap()
        .unwrap()
        .work_keys
        .is_empty());
    persistence_sqlite::test_fixtures::set_runtime_fault(
        &fixture.connection,
        persistence_sqlite::test_fixtures::RuntimeFault::BindingProgressWrite,
        false,
    )
    .unwrap();
    commits.store(0, Ordering::SeqCst);
    persist(&mut fixture, &request, &owner, &dag, &keys, Some(&binding)).unwrap();
    let repository = StructureRunRepo::new(&fixture.connection);
    assert_eq!(commits.load(Ordering::SeqCst), 1);
    assert_eq!(
        repository
            .binding_progress(&owner, &binding.0, &binding.1, &binding.2)
            .unwrap(),
        progress
    );
    assert_eq!(
        repository.activity_counts(&owner).unwrap(),
        (keys.len() as u64, 0)
    );
    assert_eq!(
        StructureRunControlRepo::new(&fixture.connection)
            .attempt_selection(&owner)
            .unwrap()
            .unwrap()
            .work_keys,
        keys
    );
}
