use crate as structure_runtime;
use crate::tests::fixture;
#[path = "../support/target_control_reader.rs"]
mod reader;
use super::runs;
#[path = "../support/target_control_fixture.rs"]
mod support;

use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use domain::structure::{
    ByteRange, ByteRangeSet, ReadDemand, ReadIntent, ReadVerification, RunState, TargetStatus,
};
use persistence_sqlite::repositories::structure_run_control_repo::{
    RunControlError, RunControlScope, StructureRunControlRepo,
};
use source_kernel::source_runtime::verification::{VerificationBatch, VerificationRequest};
use structure_runtime::structure_runtime::target_control::{
    prepare_attempt_selection, ActivityCancellation, PersistedTargetControl,
};

use support::Targets;

fn select(ids: impl IntoIterator<Item = String>) -> RunControlScope {
    RunControlScope::Targets {
        target_ids: ids.into_iter().collect(),
    }
}

#[test]
fn retry_selects_a_failed_target_and_its_original_input() {
    let mut targets = Targets::new();
    let capture = targets.capture.clone();
    let (owner, report) = targets.finish_without_source(&capture, "failed-output-retry");
    let result = report
        .target_results
        .iter()
        .find(|result| result.target_id == targets.target_ids[0])
        .unwrap();
    assert!(result.error.is_some());
    assert_eq!(report.target_results.len(), 3);
    assert!(report
        .target_results
        .iter()
        .any(|target| target.status == TargetStatus::Verified));
    let runs = persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
        &targets.fixture.connection,
    );
    let next = domain::structure::RunOwner {
        attempt_id: "retry-partial".into(),
        owner_id: "retry-owner".into(),
        ..owner.clone()
    };
    StructureRunControlRepo::new(&targets.fixture.connection)
        .retry(
            &owner,
            RunState::Partial,
            &next,
            &select([result.target_id.clone()]),
            "partial-selection",
        )
        .unwrap();
    let selection = prepare_attempt_selection(
        &targets.fixture.connection,
        &next,
        &domain::structure::StructureSubmission::from_registered(&targets.request).unwrap(),
    )
    .unwrap();
    assert_eq!(
        selection.target_ids,
        BTreeSet::from([result.target_id.clone()])
    );
    assert_eq!(
        selection.input_source_ids,
        BTreeSet::from([targets.capture.source.source_id.clone()])
    );
    assert!(selection.work_keys.is_empty());
    assert_eq!(
        runs.get_target(&owner.key, &owner.attempt_id, &result.target_id)
            .unwrap(),
        Some(result.clone())
    );
}

#[test]
fn a_target_without_a_failure_is_not_accepted_as_an_explicit_retry_target() {
    let mut targets = Targets::new();
    let independent = targets.independent.clone();
    let (owner, report) = targets.finish_without_source(&independent, "complete-target-retry");
    let result = report
        .target_results
        .iter()
        .find(|result| result.target_id == targets.target_ids[1])
        .unwrap();
    assert_eq!(result.status, TargetStatus::Verified);
    let runs = persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
        &targets.fixture.connection,
    );
    let next = domain::structure::RunOwner {
        attempt_id: "retry-complete".into(),
        owner_id: "retry-owner".into(),
        ..owner.clone()
    };
    assert!(matches!(
        StructureRunControlRepo::new(&targets.fixture.connection).retry(
            &owner,
            RunState::Partial,
            &next,
            &select([result.target_id.clone()]),
            "complete-selection"
        ),
        Err(RunControlError::TargetComplete)
    ));
    assert!(runs
        .get_attempt(&next.key, &next.attempt_id)
        .unwrap()
        .is_none());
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
            let connection = persistence_sqlite::CaseWriteSession::open_existing(&path).unwrap();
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
    let previous_state = runs
        .get_attempt(&previous.key, &previous.attempt_id)
        .unwrap()
        .unwrap()
        .state;
    assert_eq!(previous_state, RunState::Cancelled);
    assert_eq!(
        runs.get_attempt(&next.key, &next.attempt_id)
            .unwrap()
            .unwrap()
            .state,
        RunState::Queued
    );
}
