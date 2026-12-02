#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_runtime_run.rs"]
mod runs;

use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

use domain::structure::{
    ActivityState, ConflictReason, MetadataFailure, RunState, SourceCaptureRef, TargetFailure,
    TargetStatus,
};
use persistence_sqlite::repositories::{
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use rusqlite::{
    functions::FunctionFlags,
    hooks::{AuthAction, AuthContext, Authorization},
};
use structure_runtime::structure_runtime::{
    native_discovery::{native_source_seed, register_native_discovery},
    registered_registry, run, source_scope_id, ActivityDefinition, ActivitySubject,
    ExecutableRegistry, NativeActivityResult, RuntimeStart,
};

use fixture::Fixture;

fn native_source(fixture: &Fixture, id: &str) -> SourceCaptureRef {
    let bytes = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/raw/tiny.raw"),
    )
    .unwrap();
    fixture.source(id, &bytes)
}

#[test]
fn native_observation_persists_a_source_activity_and_snapshot_without_a_target_result() {
    let fixture = Fixture::new();
    let capture = native_source(&fixture, "native-source");
    let request = fixture.request(vec![capture.clone()]);
    let owner = runs::running(
        &fixture.connection,
        &request,
        "native-source-run",
        "attempt",
        "owner",
    );
    let namespace = owner.activity_run_id().unwrap();
    let seed = native_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_native_discovery(&mut registry).unwrap();
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            run_id: &namespace,
            attempt_id: &owner.attempt_id,
            owner_id: &owner.owner_id,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert!(report.target_results.is_empty());
    assert_eq!(report.native_results.len(), 1);
    assert_eq!(report.activities.len(), 1);
    let activity = &report.activities[0];
    assert_eq!(activity.state, ActivityState::Succeeded);
    let NativeActivityResult::Observation(result) = &report.native_results[&activity.work_key]
    else {
        panic!("the native source must produce its actual observation");
    };
    assert_eq!(result.capture, capture);
    assert_eq!(
        report.native_results[&activity.work_key].source_capture(),
        &capture
    );
    let receipt = StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(&owner, activity.output_receipt.as_deref().unwrap())
        .unwrap()
        .unwrap();
    let StoredStructureReceipt::Snapshot(receipt) = receipt else {
        panic!("a native observation requires its sealed snapshot receipt");
    };
    assert_eq!(
        receipt.target_id,
        ActivitySubject::Source {
            capture: capture.clone()
        }
        .identity()
        .unwrap()
    );
    assert_eq!(receipt.source_revision, capture.source);
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(
            &serde_json::to_vec(&serde_json::to_value(result).unwrap()).unwrap()
        )
    );
    let stored = StructureRunRepo::new(&fixture.connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    let definition: ActivityDefinition =
        serde_json::from_value(stored.entries[0].registration.definition.clone()).unwrap();
    assert_eq!(definition.subject.source(), Some(&capture));
    assert!(definition.requested_coverage.is_none());
    let checkpoint = StructureRunRepo::new(&fixture.connection)
        .get_checkpoint(
            &owner.key,
            &owner.attempt_id,
            &activity.work_key,
            &receipt.id,
        )
        .unwrap()
        .unwrap();
    assert_eq!(checkpoint.payload["scope"], "verified_physical");
    let saved = persistence_source::analysis_results::read_analysis_result_with_scope(
        fixture.root.path(),
        &capture.source,
        &receipt.id,
        persistence_source::analysis_results::AnalysisResultScope::VerifiedPhysical,
    )
    .unwrap();
    assert_eq!(saved.receipt, receipt);
    assert_eq!(saved.output, serde_json::to_value(result).unwrap());
    assert_eq!(
        serde_json::to_value(saved.reference).unwrap(),
        checkpoint.payload["reference"]
    );
}

#[test]
fn a_missing_native_source_records_its_failure_and_preserves_an_independent_target() {
    let fixture = Fixture::new();
    let missing = fixture.source("missing-native", &[0; 64 * 1024]);
    let truncated = fixture.source("truncated-native", &[1; 64 * 1024]);
    let intact = native_source(&fixture, "intact-native");
    let request = fixture.request(vec![missing.clone(), truncated.clone(), intact.clone()]);
    let scope = source_scope_id(&request).unwrap();
    let seeds = [&missing, &truncated, &intact]
        .into_iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "isolation",
        "attempt",
        "owner",
    );
    let namespace = owner.activity_run_id().unwrap();
    std::fs::remove_file(fixture.root.path().join("missing-native.raw")).unwrap();
    let mut registry = registered_registry().unwrap();
    register_native_discovery(&mut registry).unwrap();
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            run_id: &namespace,
            attempt_id: &owner.attempt_id,
            owner_id: &owner.owner_id,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        seeds,
        vec![],
    )
    .unwrap();
    let failed_subject = ActivitySubject::Source { capture: missing };
    let failed = report
        .activities
        .iter()
        .find(|record| record.target_id == failed_subject.identity().unwrap())
        .unwrap();
    assert_eq!(failed.state, ActivityState::Failed);
    assert!(failed.failure.is_some());
    assert!(failed.output_receipt.is_none());
    assert!(!report.native_results.contains_key(&failed.work_key));
    assert!(report
        .target_results
        .iter()
        .all(|result| result.target_id != failed.target_id));
    let truncated_subject = ActivitySubject::Source { capture: truncated };
    let truncated_activity = report
        .activities
        .iter()
        .find(|record| record.target_id == truncated_subject.identity().unwrap())
        .unwrap();
    assert_eq!(truncated_activity.state, ActivityState::Failed);
    assert_eq!(
        truncated_activity.failure,
        Some(TargetFailure::CorruptMetadata {
            reason: MetadataFailure::Truncated,
        })
    );
    assert!(truncated_activity.output_receipt.is_none());
    assert!(!report
        .native_results
        .contains_key(&truncated_activity.work_key));
    assert!(report
        .target_results
        .iter()
        .any(|result| result.status == TargetStatus::Verified));
    assert!(
        report
            .native_results
            .values()
            .any(|result| result.source_capture() == &intact),
        "independent native activity results: {:#?}",
        report.activities
    );
}

#[test]
fn source_cancellation_records_activity_failure_without_empty_coverage() {
    let fixture = Fixture::new();
    let capture = fixture.source("cancelled-native", &[0; 64 * 1024]);
    let request = fixture.request(vec![capture.clone()]);
    let owner = runs::running(
        &fixture.connection,
        &request,
        "cancel-native",
        "attempt",
        "owner",
    );
    let namespace = owner.activity_run_id().unwrap();
    let seed = native_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_native_discovery(&mut registry).unwrap();
    let cancel = Arc::new(AtomicBool::new(true));
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            run_id: &namespace,
            attempt_id: &owner.attempt_id,
            owner_id: &owner.owner_id,
            cancel: &cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert!(report.target_results.is_empty());
    assert!(report.native_results.is_empty());
    assert_eq!(report.activities.len(), 1);
    assert_eq!(report.activities[0].state, ActivityState::Cancelled);
    assert!(report.activities[0].failure.is_some());
}

#[test]
fn revoked_completed_source_preserves_historical_receipts_and_independent_current_results() {
    let mut fixture = Fixture::new();
    let revoked = native_source(&fixture, "revoked-native");
    let intact = native_source(&fixture, "available-native");
    let mut request = fixture.request(vec![revoked.clone(), intact.clone()]);
    request.resource_policy.cpu = 1;
    let scope = source_scope_id(&request).unwrap();
    let seeds = [&revoked, &intact]
        .into_iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "completed-source-availability",
        "attempt",
        "owner",
    );
    let completed = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&completed);
    fixture
        .connection
        .create_scalar_function(
            "count_completed_source_work",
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
            "CREATE TEMP TRIGGER count_completed_source_work
             AFTER UPDATE OF state ON structure_activities WHEN NEW.state='succeeded'
             BEGIN SELECT count_completed_source_work(); END;",
        )
        .unwrap();
    let revocation = Arc::new(AtomicBool::new(false));
    let fired = Arc::clone(&revocation);
    let source = revoked.source.clone();
    let observed = Arc::clone(&completed);
    fixture
        .connection
        .authorizer(Some(move |context: AuthContext<'_>| {
            if matches!(
                context.action,
                AuthAction::Read {
                    table_name: "structure_activities",
                    column_name: "output_receipt",
                }
            ) && observed.load(Ordering::Acquire) == 6
                && !fired.swap(true, Ordering::AcqRel)
            {
                source_kernel::source_runtime::invalidate_source(
                    &source.case_id,
                    &source.source_id,
                );
            }
            Authorization::Allow
        }))
        .unwrap();
    let mut registry = registered_registry().unwrap();
    register_native_discovery(&mut registry).unwrap();
    let outcome = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            run_id: &owner.activity_run_id().unwrap(),
            attempt_id: &owner.attempt_id,
            owner_id: &owner.owner_id,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        seeds,
        vec![],
    );
    fixture
        .connection
        .authorizer(None::<fn(AuthContext<'_>) -> Authorization>)
        .unwrap();
    let report = outcome.unwrap();
    assert!(
        revocation.load(Ordering::Acquire),
        "the report receipt read must revoke after six committed successes; completed={}; activities={:#?}",
        completed.load(Ordering::Acquire),
        report.activities,
    );
    assert_eq!(completed.load(Ordering::Acquire), 6);
    assert_eq!(report.activities.len(), 6);
    assert!(report.activities.iter().all(|activity| {
        activity.state == ActivityState::Succeeded
            && activity.failure.is_none()
            && activity.output_receipt.is_some()
    }));
    assert_eq!(report.unavailable_activities.len(), 3);
    let revoked_subject = ActivitySubject::Source {
        capture: revoked.clone(),
    };
    let activity = report
        .activities
        .iter()
        .find(|activity| activity.target_id == revoked_subject.identity().unwrap())
        .unwrap();
    assert_eq!(
        report.unavailable_activities.get(&activity.work_key),
        Some(&TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        })
    );
    assert_eq!(
        report.native_results[&activity.work_key].source_capture(),
        &revoked
    );
    let intact_subject = ActivitySubject::Source { capture: intact };
    let independent = report
        .activities
        .iter()
        .find(|activity| activity.target_id == intact_subject.identity().unwrap())
        .unwrap();
    assert!(!report
        .unavailable_activities
        .contains_key(&independent.work_key));
    assert_eq!(report.target_results.len(), 2);
    assert_eq!(
        report
            .target_results
            .iter()
            .filter(|target| target.status == TargetStatus::Verified)
            .count(),
        1
    );
    let unavailable = report
        .target_results
        .iter()
        .find(|target| target.status == TargetStatus::Conflicted)
        .unwrap();
    unavailable.validate().unwrap();
    assert!(unavailable.evidence_ids.is_empty());
    let repository = StructureRunRepo::new(&fixture.connection);
    let stored = repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(stored
        .entries
        .iter()
        .all(|entry| report.activities.contains(&entry.registration.activity)));
    let receipt_id = activity.output_receipt.as_deref().unwrap();
    let receipt = StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(&owner, receipt_id)
        .unwrap()
        .unwrap();
    let StoredStructureReceipt::Snapshot(receipt) = receipt else {
        panic!("a completed native source retains its snapshot receipt")
    };
    assert_eq!(receipt.source_revision, revoked.source);
    let checkpoint = repository
        .latest_checkpoint(&owner.key, &owner.attempt_id, &activity.work_key)
        .unwrap()
        .unwrap();
    assert_eq!(checkpoint.checkpoint_id, receipt_id);
    let transaction = rusqlite::Transaction::new_unchecked(
        &fixture.connection,
        rusqlite::TransactionBehavior::Immediate,
    )
    .unwrap();
    let pending = StructureRunRepo::new(&transaction);
    for (key, failure) in &report.unavailable_activities {
        pending
            .record_activity_unavailability_in_transaction(&owner, key, failure)
            .unwrap();
    }
    for target in &report.target_results {
        pending
            .record_target_in_transaction(&owner, target)
            .unwrap();
    }
    pending
        .transition_in_transaction(&owner, RunState::Running, RunState::Partial)
        .unwrap();
    transaction.commit().unwrap();
    assert_eq!(
        repository
            .get_checkpoint(
                &owner.key,
                &owner.attempt_id,
                &activity.work_key,
                receipt_id
            )
            .unwrap(),
        Some(checkpoint)
    );
    assert_eq!(
        repository
            .activity_unavailability(&owner.key, &owner.attempt_id, &activity.work_key)
            .unwrap(),
        report
            .unavailable_activities
            .get(&activity.work_key)
            .cloned()
    );
    assert_eq!(
        StructureReceiptRepo::new(&fixture.connection)
            .get_for_run(&owner, receipt_id)
            .unwrap(),
        Some(StoredStructureReceipt::Snapshot(receipt))
    );
}
