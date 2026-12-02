#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/target_control_reader.rs"]
mod reader;
#[path = "support/structure_runtime_run.rs"]
mod runs;
#[path = "support/target_control_fixture.rs"]
mod support;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use domain::structure::{
    ActivityState, ByteRange, ByteRangeSet, ReadDemand, ReadIntent, ReadVerification, RunState,
    TargetCoverage, TargetResult, TargetStatus,
};
use persistence_sqlite::repositories::structure_run_control_repo::{
    RunControlScope, StructureRunControlRepo,
};
use source_kernel::source_runtime::verification::{VerificationBatch, VerificationRequest};
use structure_runtime::structure_runtime::{
    target_control::{
        plan_retry, ActivityCancellation, PersistedTargetControl, RetryState, TargetConsumers,
        TargetControlError,
    },
    ActivityDag,
};

use support::Targets;

fn select(ids: impl IntoIterator<Item = String>) -> RunControlScope {
    RunControlScope::Targets {
        target_ids: ids.into_iter().collect(),
    }
}

#[test]
fn retry_selects_only_the_failed_target_and_reuses_its_verified_shared_dependency() {
    let targets = Targets::new();
    let owner = targets.running("retry-plan");
    let read = Arc::new(AtomicBool::new(false));
    let batch = VerificationBatch::new(None).unwrap();
    let proof = targets.verify(
        &batch,
        &targets.capture,
        ByteRange::new(0, 4096).unwrap(),
        vec![targets.shared_key.clone()],
        &read,
    );
    proof.validate().unwrap();
    let states = BTreeMap::from([
        (targets.shared_key.clone(), ActivityState::Succeeded),
        (targets.target_keys[0].clone(), ActivityState::Failed),
    ]);
    let failure = targets.expired_result(0);
    let runs = persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
        &targets.fixture.connection,
    );
    runs.record_target(&owner, &failure).unwrap();
    let actual = runs
        .get_target(&owner.key, &owner.attempt_id, &failure.target_id)
        .unwrap()
        .unwrap();
    let results = BTreeMap::from([(actual.target_id.clone(), actual)]);
    let unavailable = BTreeSet::new();
    let reusable = BTreeSet::from([targets.shared_key.clone()]);
    let retry = plan_retry(
        &targets.dag,
        &targets.consumers,
        &select([targets.target_ids[0].clone()]),
        RetryState {
            attempt_state: RunState::Partial,
            targets: &results,
            activities: &states,
            unavailable_work: &unavailable,
            incomplete_work: &unavailable,
            reusable_work: &reusable,
            goal_results: &[],
        },
    )
    .unwrap();
    assert_eq!(
        retry.targets,
        BTreeSet::from([targets.target_ids[0].clone()])
    );
    assert_eq!(
        retry.execute_work,
        BTreeSet::from([targets.target_keys[0].clone()])
    );
    assert_eq!(retry.reuse_work, reusable);
    assert!(!retry.execute_work.contains(&targets.independent_key));
    let selected = retry
        .demand(
            &targets.request,
            &targets.dag,
            &targets.consumers,
            BTreeSet::new(),
        )
        .unwrap();
    assert!(selected.needs(&targets.shared_key));
    assert!(!selected.needs(&targets.target_keys[1]));
    assert!(!selected.needs(&targets.independent_key));
}

#[test]
fn a_target_without_a_failure_is_not_accepted_as_an_explicit_retry_target() {
    let targets = Targets::new();
    let proof = targets.verify(
        &VerificationBatch::new(None).unwrap(),
        &targets.capture,
        ByteRange::new(2048, 2048).unwrap(),
        vec![targets.target_ids[1].clone()],
        &AtomicBool::new(false),
    );
    let result = targets.verified_result(1, &proof);
    let states = BTreeMap::from([(targets.target_keys[1].clone(), ActivityState::Succeeded)]);
    let results = BTreeMap::from([(result.target_id.clone(), result)]);
    let empty = BTreeSet::new();
    assert!(matches!(
        plan_retry(&targets.dag, &targets.consumers, &select([targets.target_ids[1].clone()]),
            RetryState { attempt_state: RunState::Partial, targets: &results, activities: &states, unavailable_work: &empty, incomplete_work: &empty, reusable_work: &empty, goal_results: &[] }),
        Err(TargetControlError::NotRetryable(id)) if id == targets.target_ids[1]
    ));
}

#[test]
fn persisted_cancel_during_a_real_read_keeps_the_other_target_scope_usable() {
    let targets = Targets::new();
    let owner = targets.running("cancel-during-read");
    let plan = targets.plan(&owner);
    let scope = evidence_access::structure_access::acquire_registered_scope(
        &targets.fixture.connection,
        targets.fixture.root.path(),
        &targets.capture.source,
    )
    .unwrap();
    let mut activities = ActivityCancellation::default();
    let token = activities
        .token(&targets.dag, &plan, &targets.target_keys[0])
        .unwrap();
    let (started, first_read) = std::sync::mpsc::sync_channel(0);
    let (resume, resumed) = std::sync::mpsc::sync_channel(0);
    let path = targets.fixture.root.path().join("app.db");
    let target_id = targets.target_ids[0].clone();
    let request = &targets.request;
    let dag = targets.dag.clone();
    let consumers = &targets.consumers;
    let batch = VerificationBatch::new(None).unwrap();
    let completed = targets.verify(
        &batch,
        &targets.capture,
        ByteRange::new(2048, 2048).unwrap(),
        vec![targets.target_ids[1].clone()],
        &AtomicBool::new(false),
    );
    assert_eq!(scope.fingerprint(), completed.receipt().scope_fingerprint);
    let demand = ReadDemand::new(
        targets.capture.source.clone(),
        format!(
            "source-revision:{}:{}",
            targets.capture.source.source_id, targets.capture.source.revision
        ),
        ReadIntent::ContentRead,
        ByteRangeSet::full(4096).unwrap(),
        targets.request.resource_policy.priority,
        None,
        true,
        targets.target_ids[..2].to_vec(),
        ReadVerification::ContentDigest,
    )
    .unwrap();
    let raw = targets.fixture.root.path().join("shared-control.raw");
    let expected = infrastructure::hashing::sha256_bytes(&targets.bytes);
    let read_bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));
    std::thread::scope(|threads| {
        let writer = threads.spawn(move || {
            first_read
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
            let connection = persistence_sqlite::open_existing(&path).unwrap();
            StructureRunControlRepo::new(&connection)
                .cancel(&owner, &select([target_id]))
                .unwrap();
            let updated = PersistedTargetControl::load(&connection, &owner)
                .unwrap()
                .demand(request, &dag, consumers)
                .unwrap();
            activities.synchronize(&updated).unwrap();
            resume.send(()).unwrap();
        });
        let error = batch
            .verify(
                scope,
                VerificationRequest {
                    demand: &demand,
                    adapter_version: "registered-source/2",
                    policy_version: "registered-range-v1",
                    expected_sha256: Some(&expected),
                    fresh: false,
                    selected_plan: None,
                },
                &token,
                || {
                    let factory = evidence_access::source_runtime::open_factory(
                        &raw,
                        &domain::DataSourceKind::Raw,
                    )?;
                    Ok(Box::new(reader::ReadGate::new(
                        factory.open_reader()?,
                        started,
                        resumed,
                        read_bytes.clone(),
                    ))
                        as Box<dyn evidence_core::EvidenceReader>)
                },
            )
            .unwrap_err();
        writer.join().unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
        completed.validate().unwrap();
    });
    assert!(token.load(Ordering::Acquire));
    assert_eq!(read_bytes.load(Ordering::Acquire), 128);
    assert_eq!(batch.stats().unwrap().verified_bytes, 2048);
    completed.validate().unwrap();
}

#[test]
fn partial_target_retries_its_output_even_when_the_previous_activity_succeeded() {
    let targets = Targets::new();
    let owner = targets.running("partial-output-retry");
    let batch = VerificationBatch::new(None).unwrap();
    let partial = targets.verify(
        &batch,
        &targets.capture,
        ByteRange::new(0, 1024).unwrap(),
        vec![targets.target_ids[0].clone()],
        &AtomicBool::new(false),
    );
    let shared = targets.verify(
        &batch,
        &targets.capture,
        ByteRange::new(0, 4096).unwrap(),
        vec![targets.shared_key.clone()],
        &AtomicBool::new(false),
    );
    partial.validate().unwrap();
    shared.validate().unwrap();
    let mut result = TargetResult {
        target_id: targets.target_ids[0].clone(),
        status: TargetStatus::Partial,
        required_capabilities: BTreeSet::from([domain::structure::CapabilityKind::BlockRange]),
        coverage: targets
            .dag
            .get(&targets.target_keys[0])
            .unwrap()
            .requested_coverage
            .clone()
            .unwrap(),
        evidence_ids: BTreeSet::from([partial.receipt().id.clone()]),
        error: None,
    };
    let TargetCoverage::Bytes(coverage) = &mut result.coverage else {
        unreachable!()
    };
    coverage.verified = partial.receipt().ranges.ranges().to_vec();
    coverage.unknown = vec![ByteRange::new(1024, 1024).unwrap()];
    result.validate().unwrap();
    let runs = persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
        &targets.fixture.connection,
    );
    runs.record_target(&owner, &result).unwrap();
    let actual = runs
        .get_target(&owner.key, &owner.attempt_id, &result.target_id)
        .unwrap()
        .unwrap();
    let results = BTreeMap::from([(actual.target_id.clone(), actual)]);
    let states = BTreeMap::from([
        (targets.shared_key.clone(), ActivityState::Succeeded),
        (targets.target_keys[0].clone(), ActivityState::Succeeded),
    ]);
    let empty = BTreeSet::new();
    let reusable = BTreeSet::from([targets.shared_key.clone(), targets.target_keys[0].clone()]);
    let retry = plan_retry(
        &targets.dag,
        &targets.consumers,
        &select([targets.target_ids[0].clone()]),
        RetryState {
            attempt_state: RunState::Partial,
            targets: &results,
            activities: &states,
            unavailable_work: &empty,
            incomplete_work: &empty,
            reusable_work: &reusable,
            goal_results: &[],
        },
    )
    .unwrap();
    assert_eq!(
        retry.execute_work,
        BTreeSet::from([targets.target_keys[0].clone()])
    );
    assert_eq!(
        retry.reuse_work,
        BTreeSet::from([targets.shared_key.clone()])
    );
}

#[test]
fn a_cancelled_queued_attempt_can_select_one_unexecuted_original_target() {
    use persistence_sqlite::repositories::{
        job_repo::JobRepo, structure_run_repo::StructureRunRepo,
    };
    let targets = Targets::new();
    let job = JobRepo::new(&targets.fixture.connection)
        .create(&targets.fixture.case_id.0, "target retry")
        .unwrap();
    let mut registration =
        runs::registration(&targets.request, "queued-retry", "first", "first-owner");
    registration.job_id = Some(job.0);
    let runs = StructureRunRepo::new(&targets.fixture.connection);
    let previous = runs.create(&registration).unwrap().run.registration.owner;
    StructureRunControlRepo::new(&targets.fixture.connection)
        .cancel(&previous, &RunControlScope::Run)
        .unwrap();
    runs.transition(&previous, RunState::Queued, RunState::Cancelled)
        .unwrap();
    let mut next = previous.clone();
    next.attempt_id = "second".into();
    next.owner_id = "second-owner".into();
    StructureRunControlRepo::new(&targets.fixture.connection)
        .retry(
            &previous,
            RunState::Cancelled,
            &next,
            &select([targets.target_ids[0].clone()]),
            "queued-one",
        )
        .unwrap();
    let persisted = PersistedTargetControl::load(&targets.fixture.connection, &next).unwrap();
    assert_eq!(persisted.retry_from.as_ref(), Some(&previous));
    let selection =
        structure_runtime::structure_runtime::target_control::prepare_attempt_selection(
            &targets.fixture.connection,
            &next,
            &domain::structure::StructureSubmission::from_registered(&targets.request).unwrap(),
        )
        .unwrap();
    assert_eq!(
        selection.target_ids,
        BTreeSet::from([targets.target_ids[0].clone()])
    );
    assert_eq!(
        selection.input_source_ids,
        BTreeSet::from(["shared-control".into()])
    );
    assert!(selection.work_keys.is_empty());
    let attempt_state = runs
        .get_attempt(&previous.key, &previous.attempt_id)
        .unwrap()
        .unwrap()
        .state;
    let empty_dag = ActivityDag::new(64, 256).unwrap();
    let consumers = TargetConsumers::new(&targets.request).unwrap();
    let results = BTreeMap::new();
    let states = BTreeMap::new();
    let empty = BTreeSet::new();
    let retry = plan_retry(
        &empty_dag,
        &consumers,
        persisted.selection.as_ref().unwrap(),
        RetryState {
            attempt_state,
            targets: &results,
            activities: &states,
            unavailable_work: &empty,
            incomplete_work: &empty,
            reusable_work: &empty,
            goal_results: &[],
        },
    )
    .unwrap();
    assert_eq!(
        retry.targets,
        BTreeSet::from([targets.target_ids[0].clone()])
    );
    assert_eq!(retry.unresolved_targets, retry.targets);
    assert!(retry.execute_work.is_empty());
}
