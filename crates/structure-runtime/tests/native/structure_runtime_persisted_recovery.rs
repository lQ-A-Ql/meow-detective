use crate::{catalog_fixture, fixture as raw_fixture, runs};

use domain::structure::{
    ActivityState, SourceCaptureRef, StructureAttemptRef, StructureSubmission, TargetStatus,
};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_runtime::VerificationBatch;
use structure_runtime::structure_runtime::published_source_seed;
use structure_runtime::structure_runtime::register_published_catalog;
use structure_runtime::structure_runtime::registered_registry;
use structure_runtime::structure_runtime::registered_source_seed;
use structure_runtime::structure_runtime::run;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::ExecutableRegistry;
use structure_runtime::structure_runtime::NativeActivityResult;
use structure_runtime::structure_runtime::RuntimeError;
use structure_runtime::structure_runtime::RuntimeReport;
use structure_runtime::structure_runtime::RuntimeStart;

fn execute(
    root: &std::path::Path,
    cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    connection: &mut persistence_sqlite::CaseWriteSession,
    capture: &SourceCaptureRef,
    request: &domain::structure::StructureRequest,
    owner: &domain::structure::RunOwner,
) -> Result<RuntimeReport, RuntimeError> {
    let mut registry = ExecutableRegistry::new(8)?;
    register_published_catalog(&mut registry)?;
    let seed = published_source_seed(connection, capture, &source_scope_id(request)?)?;
    run(
        RuntimeStart {
            connection,
            case_root: root,
            request,
            submission: &StructureSubmission::from_registered(request).unwrap(),
            registry: &registry,
            owner,
            cancel,
        },
        vec![seed],
        vec![],
    )
}

#[test]
fn succeeded_native_activity_requires_its_saved_output_checkpoint() {
    let mut fixture = catalog_fixture::Fixture::new();
    let input = fixture.observed_directory("native-recovery");
    let request = fixture.request(vec![input.capture.clone()]);
    let owner = fixture.running(&request, "native-recovery");
    let report = execute(
        fixture.root.path(),
        &fixture.cancel,
        &mut fixture.connection,
        &input.capture,
        &request,
        &owner,
    )
    .unwrap();
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    let key = report
        .native_results
        .iter()
        .find_map(|(key, result)| {
            matches!(result, NativeActivityResult::PublishedCatalog(_)).then(|| key.clone())
        })
        .unwrap();
    let receipt = report
        .activities
        .iter()
        .find(|activity| activity.work_key == key)
        .unwrap()
        .output_receipt
        .as_ref()
        .unwrap()
        .clone();
    let receipts = report
        .activities
        .iter()
        .map(|activity| (activity.work_key.clone(), activity.output_receipt.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    let checkpoint = StructureRunRepo::new(&fixture.connection)
        .get_checkpoint(&owner.key, &owner.attempt_id, &key, &receipt)
        .unwrap()
        .unwrap();
    assert_eq!(checkpoint.payload["kind"], "snapshot");
    assert_eq!(checkpoint.payload["nativeKind"], "published_catalog");
    assert!(checkpoint.payload["reference"].is_object());
    assert!(checkpoint.payload["scope"].is_string());
    assert!(checkpoint.payload.get("sourceComplete").is_some());
    assert!(checkpoint.payload.get("processingComplete").is_some());
    assert!(checkpoint.payload.get("snapshot").is_none());
    drop(report);
    let mut connection =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    let resumed = execute(
        fixture.root.path(),
        &fixture.cancel,
        &mut connection,
        &input.capture,
        &request,
        &owner,
    )
    .unwrap();
    assert_eq!(
        resumed
            .activities
            .iter()
            .map(|activity| (activity.work_key.clone(), activity.output_receipt.clone()))
            .collect::<std::collections::BTreeMap<_, _>>(),
        receipts,
    );
    drop(resumed);
    let changed = persistence_sqlite::test_fixtures::remove_activity_checkpoint(
        &fixture.connection,
        &owner,
        &key,
        &receipt,
    )
    .unwrap();
    assert_eq!(changed, 1);
    assert!(matches!(
        execute(
            fixture.root.path(),
            &fixture.cancel,
            &mut connection,
            &input.capture,
            &request,
            &owner
        ),
        Err(RuntimeError::InvalidOutput)
    ));
}

fn execute_range(
    root: &std::path::Path,
    connection: &mut persistence_sqlite::CaseWriteSession,
    capture: &SourceCaptureRef,
    request: &domain::structure::StructureRequest,
    owner: &domain::structure::RunOwner,
) -> Result<RuntimeReport, RuntimeError> {
    let registry = registered_registry()?;
    let seed = registered_source_seed(connection, capture, &source_scope_id(request)?)?;
    run(
        RuntimeStart {
            connection,
            case_root: root,
            request,
            submission: &StructureSubmission::from_registered(request).unwrap(),
            registry: &registry,
            owner,
            cancel: &std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    )
}

#[test]
fn raw_range_two_stage_recovery_keeps_original_work_receipts_and_output_metadata() {
    assert_raw_range_two_stage_recovery(1);
}

#[test]
fn raw_range_two_stage_recovery_with_default_page_rows() {
    assert_raw_range_two_stage_recovery(512);
}

#[test]
fn unavailable_parent_metadata_restores_its_saved_child_and_keeps_independent_receipts() {
    use domain::structure::{ConflictReason, TargetFailure};
    use persistence_sqlite::repositories::SourceRevisionRepo;
    use std::sync::{atomic::AtomicBool, Arc};

    let mut fixture = raw_fixture::Fixture::new();
    let first = fixture.source("unavailable-parent", b"original acquired bytes");
    let other = fixture.source("independent-parent", b"independent acquired bytes");
    let mut request = fixture.request(vec![first.clone(), other.clone()]);
    request.resource_policy.page_rows = 1;
    let owner = runs::running(
        &fixture.connection,
        &request,
        "unavailable-recovery",
        "attempt",
        "owner",
    );
    let registry = registered_registry().unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = [&first, &other]
        .into_iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect::<Vec<_>>();
    let cancel = Arc::new(AtomicBool::new(false));
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let execute = |connection: &mut persistence_sqlite::CaseWriteSession| {
        run(
            RuntimeStart {
                connection,
                case_root: fixture.root.path(),
                request: &request,
                submission: &submission,
                registry: &registry,
                owner: &owner,
                cancel: &cancel,
            },
            seeds.clone(),
            vec![],
        )
        .unwrap()
    };
    let original = execute(&mut fixture.connection);
    assert_eq!(original.activities.len(), 4);
    assert!(original
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    let prior = original.activities.clone();
    let original_evidence = original
        .target_results
        .iter()
        .flat_map(|target| target.evidence_ids.clone())
        .collect::<std::collections::BTreeSet<_>>();
    drop(original);
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    let (_, mut content) = revisions
        .current(&first.source.case_id, &first.source.source_id)
        .unwrap();
    content.metadata_identity = Some("replaced acquired source".into());
    content.metadata_identity_status = domain::structure::DigestVerification::Recorded;
    revisions
        .bind(
            &first.source.case_id,
            &first.source.source_id,
            &content,
            true,
        )
        .unwrap();
    let mut connection =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    let resumed = execute(&mut connection);
    assert_eq!(resumed.activities, prior);
    assert_eq!(resumed.unavailable_activities.len(), 2);
    assert!(resumed.unavailable_activities.values().any(|failure| {
        *failure
            == TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged,
            }
    }));
    let failed = resumed
        .target_results
        .iter()
        .find(|target| target.error.is_some())
        .unwrap();
    assert_eq!(
        failed.error,
        Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged
        })
    );
    assert!(failed.evidence_ids.is_empty());
    let intact = resumed
        .target_results
        .iter()
        .find(|target| target.status == TargetStatus::Verified)
        .unwrap();
    assert!(intact
        .evidence_ids
        .iter()
        .all(|receipt| original_evidence.contains(receipt)));
    let receipt = StructureReceiptRepo::new(&connection)
        .get_for_run(&owner, intact.evidence_ids.first().unwrap())
        .unwrap()
        .unwrap();
    let StoredStructureReceipt::Range(receipt) = receipt else {
        panic!("actual independent receipt");
    };
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(b"independent acquired bytes")
    );
}

fn assert_raw_range_two_stage_recovery(page_rows: u32) {
    let mut fixture = raw_fixture::Fixture::new();
    let capture = fixture.source("range-recovery", b"original bounded RAW range content");
    let mut request = fixture.request(vec![capture.clone()]);
    request.resource_policy.page_rows = page_rows;
    let owner = runs::running(
        &fixture.connection,
        &request,
        "range-recovery",
        "range-attempt",
        "range-owner",
    );
    let report = execute_range(
        fixture.root.path(),
        &mut fixture.connection,
        &capture,
        &request,
        &owner,
    )
    .unwrap();
    assert_eq!(report.activities.len(), 2);
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    assert_eq!(report.target_results.len(), 1);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    assert_eq!(report.read_plans.len(), 1);
    let work_receipts = report
        .activities
        .iter()
        .map(|activity| {
            (
                activity.work_key.clone(),
                activity.output_receipt.clone().unwrap(),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let receipt_id = work_receipts.values().next().unwrap().clone();
    assert!(work_receipts.values().all(|id| id == &receipt_id));
    let stored = StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(&owner, &receipt_id)
        .unwrap()
        .unwrap();
    let StoredStructureReceipt::Range(receipt) = stored else {
        panic!("the RAW range must keep its actual verification receipt");
    };
    let targets = report.target_results.clone();
    let read_plans = report.read_plans.clone();
    drop(report);
    let mut connection =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    let checkpoints = {
        let repository = StructureRunRepo::new(&connection);
        let mut checkpoints = std::collections::BTreeMap::new();
        let mut cursor = None;
        loop {
            let page = repository
                .list_activities(
                    &owner.key,
                    &owner.attempt_id,
                    RunPageRequest {
                        limit: page_rows as u16,
                        cursor,
                        ..Default::default()
                    },
                )
                .unwrap();
            for stored in page.entries {
                let activity = stored.registration.activity;
                let checkpoint = repository
                    .get_checkpoint(
                        &owner.key,
                        &owner.attempt_id,
                        &activity.work_key,
                        activity.output_receipt.as_deref().unwrap(),
                    )
                    .unwrap()
                    .unwrap();
                assert_eq!(checkpoint.payload["kind"], "range");
                assert!(checkpoint.payload.get("reference").is_none());
                checkpoints.insert(activity.work_key, checkpoint);
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(checkpoints.len(), 2);
        checkpoints
    };
    let resumed = execute_range(
        fixture.root.path(),
        &mut connection,
        &capture,
        &request,
        &owner,
    )
    .unwrap();
    assert_eq!(resumed.target_results, targets);
    assert_eq!(resumed.read_plans, read_plans);
    assert_eq!(
        resumed
            .activities
            .iter()
            .map(|activity| (
                activity.work_key.clone(),
                activity.output_receipt.clone().unwrap()
            ))
            .collect::<std::collections::BTreeMap<_, _>>(),
        work_receipts
    );
    let repository = StructureRunRepo::new(&connection);
    for (key, original) in &checkpoints {
        assert_eq!(
            repository
                .get_checkpoint(&owner.key, &owner.attempt_id, key, &original.checkpoint_id)
                .unwrap()
                .as_ref(),
            Some(original)
        );
    }
    drop(resumed);
    assert_range_restore_owner_scope_and_io(&fixture, &connection, &owner, receipt);
    let key = work_receipts.keys().next().unwrap();
    persistence_sqlite::test_fixtures::remove_activity_checkpoint(
        &connection,
        &owner,
        key,
        &receipt_id,
    )
    .unwrap();
    assert!(matches!(
        execute_range(
            fixture.root.path(),
            &mut connection,
            &capture,
            &request,
            &owner
        ),
        Err(RuntimeError::InvalidOutput)
    ));
}

fn assert_range_restore_owner_scope_and_io(
    fixture: &raw_fixture::Fixture,
    connection: &persistence_sqlite::CaseWriteSession,
    owner: &domain::structure::RunOwner,
    receipt: domain::structure::VerificationReceipt,
) {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let batch = VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: owner.attempt_id.clone(),
        owner: owner.owner_id.clone(),
    }))
    .unwrap();
    let restored = batch
        .restore(receipt.clone(), &cancel, || {
            evidence_access::structure_access::acquire_registered_scope(
                connection,
                fixture.root.path(),
                &receipt.source_revision,
            )
            .map_err(std::io::Error::other)
        })
        .unwrap();
    assert_eq!(restored.receipt(), &receipt);
    assert_eq!(batch.stats().unwrap().verified_bytes, 0);
    let wrong_owner = VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: owner.attempt_id.clone(),
        owner: "another-real-owner".into(),
    }))
    .unwrap();
    let error = wrong_owner
        .restore(receipt.clone(), &cancel, || {
            evidence_access::structure_access::acquire_registered_scope(
                connection,
                fixture.root.path(),
                &receipt.source_revision,
            )
            .map_err(std::io::Error::other)
        })
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    let unrelated = fixture.source("unrelated-range-scope", b"independent actual RAW source");
    let another_batch = VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: owner.attempt_id.clone(),
        owner: owner.owner_id.clone(),
    }))
    .unwrap();
    let error = another_batch
        .restore(receipt, &cancel, || {
            evidence_access::structure_access::acquire_registered_scope(
                connection,
                fixture.root.path(),
                &unrelated.source,
            )
            .map_err(std::io::Error::other)
        })
        .unwrap_err();
    assert_eq!(
        structure_runtime::structure_runtime::classify_input_error(&error),
        Some(domain::structure::TargetFailure::Conflicted {
            reason: domain::structure::ConflictReason::InputChanged,
        })
    );
    assert_eq!(another_batch.stats().unwrap().verified_bytes, 0);
}
