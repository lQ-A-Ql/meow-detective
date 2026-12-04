#[path = "../support/core_runtime_fixture.rs"]
mod fixture;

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
use persistence_sqlite::repositories::structure_run_repo::{
    RunPageRequest, RunRegistration, RunRepoError, StructureRunRepo, MAX_DEPENDENCIES,
    MAX_RECORD_BYTES, MAX_REGISTRATION_BATCH, MAX_REGISTRATION_BYTES,
    MAX_REGISTRATION_DEPENDENCIES,
};
use rusqlite::params;

use super::{register, ActivityDag, RuntimeError, RuntimeStart};
use crate::structure_runtime::{
    registered_registry, source_scope_id, ActivityDefinition, ActivitySubject,
};
use fixture::Fixture;

fn running(fixture: &Fixture) -> (StructureRequest, RunOwner) {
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
    fixture: &Fixture,
    request: &StructureRequest,
    owner: &RunOwner,
    dag: &ActivityDag,
    keys: &BTreeSet<String>,
) -> Result<(), RuntimeError> {
    let registry = registered_registry().unwrap();
    let activity_run_id = owner.activity_run_id().unwrap();
    register(
        &RuntimeStart {
            connection: &fixture.connection,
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
        None,
    )
    .map(|_| ())
}

fn count_commits(fixture: &mut Fixture) -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let observed = count.clone();
    fixture
        .connection
        .commit_hook(Some(move || {
            observed.fetch_add(1, Ordering::SeqCst);
            false
        }))
        .unwrap();
    count
}

#[test]
fn a_dependency_chain_crosses_registration_batches_in_parent_order() {
    let mut fixture = Fixture::new();
    let (request, owner) = running(&fixture);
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
    persist(&fixture, &request, &owner, &dag, &keys).unwrap();
    assert_eq!(commits.load(Ordering::SeqCst), 2);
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
        if let persistence_sqlite::repositories::structure_run_repo::RunEvent::ActivityRegistered {
            work_key,
        } = event.event
        {
            assert!(repository.dependencies(&owner.key, &work_key).unwrap().is_subset(&registered));
            registered.insert(work_key);
        }
    }
    assert_eq!(registered, keys);
    assert!(fixture.connection.is_autocommit());
    let sequence = repository.get(&owner.key).unwrap().unwrap().event_sequence;
    persist(&fixture, &request, &owner, &dag, &keys).unwrap();
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().event_sequence,
        sequence
    );
    let count: usize = fixture.connection.query_row(
        "SELECT COUNT(*) FROM structure_run_activity_links WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3",
        params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
        |row| row.get(0),
    ).unwrap();
    assert_eq!(count, definitions.len());
}

#[test]
fn definition_bytes_split_registration_before_the_row_limit() {
    let mut fixture = Fixture::new();
    let (request, owner) = running(&fixture);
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
    persist(&fixture, &request, &owner, &dag, &keys).unwrap();
    assert_eq!(commits.load(Ordering::SeqCst), 2);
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
fn dependency_budget_splits_new_children_and_keeps_previously_registered_parents() {
    let mut fixture = Fixture::new();
    let (request, owner) = running(&fixture);
    let mut dag = ActivityDag::new(1024, 4096).unwrap();
    let parents = dag
        .insert_batch(
            (0..16)
                .map(|ordinal| definition(&request, ordinal, BTreeSet::new(), 0))
                .collect(),
        )
        .unwrap();
    persist(&fixture, &request, &owner, &dag, &parents).unwrap();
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
    persist(&fixture, &request, &owner, &dag, &children).unwrap();
    assert_eq!(commits.load(Ordering::SeqCst), 2);
    let repository = StructureRunRepo::new(&fixture.connection);
    for child in &children {
        assert_eq!(repository.dependencies(&owner.key, child).unwrap(), parents);
    }
    let links: usize = fixture
        .connection
        .query_row(
            "SELECT COUNT(*) FROM structure_run_activity_links
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(links, parents.len() + children.len());
}

#[test]
fn exactly_the_registration_row_limit_uses_one_transaction() {
    let mut fixture = Fixture::new();
    let (request, owner) = running(&fixture);
    let mut dag = ActivityDag::new(1024, 4096).unwrap();
    let keys = dag
        .insert_batch(
            (0..MAX_REGISTRATION_BATCH as u64)
                .map(|ordinal| definition(&request, ordinal, BTreeSet::new(), 0))
                .collect(),
        )
        .unwrap();
    let commits = count_commits(&mut fixture);
    persist(&fixture, &request, &owner, &dag, &keys).unwrap();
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
    let (request, owner) = running(&fixture);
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
        persist(&fixture, &request, &owner, &dag, &keys),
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
    let (request, owner) = running(&fixture);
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
        persist(&fixture, &request, &owner, &dag, &keys),
        Err(RuntimeError::RunStorage(RunRepoError::Limit(
            "activity dependencies"
        )))
    ));
    assert_eq!(commits.load(Ordering::SeqCst), 0);
}

#[test]
fn a_parent_missing_from_the_current_attempt_is_not_silently_accepted() {
    let fixture = Fixture::new();
    let (request, owner) = running(&fixture);
    let mut dag = ActivityDag::new(1024, 4096).unwrap();
    let parents = dag
        .insert_batch(vec![definition(&request, 0, BTreeSet::new(), 0)])
        .unwrap();
    let children = dag
        .insert_batch(vec![definition(&request, 1, parents, 0)])
        .unwrap();
    let repository = StructureRunRepo::new(&fixture.connection);
    let before = repository.get(&owner.key).unwrap().unwrap();
    assert!(matches!(
        persist(&fixture, &request, &owner, &dag, &children),
        Err(RuntimeError::RunStorage(RunRepoError::NotFound))
    ));
    assert_eq!(repository.get(&owner.key).unwrap().unwrap(), before);
    assert!(repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .is_empty());
}
