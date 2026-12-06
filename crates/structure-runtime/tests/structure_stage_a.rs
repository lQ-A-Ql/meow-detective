#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_runtime_derived_fixture.rs"]
mod native;
#[path = "support/structure_runtime_run.rs"]
mod runs;
#[path = "support/sealed_native_trace.rs"]
mod sealed;
#[path = "support/native_operation_trace.rs"]
mod trace;

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    ByteRange, NativeReadPlanRef, StructureGoal, StructureSubmission, TargetSelector, TargetStatus,
};
use evidence_access::structure_access::plan_registered_read_operations;
use persistence_sqlite::repositories::{
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_repo::StructureRunRepo,
};
use structure_runtime::structure_runtime::{
    registered_registry, registered_source_seed, run, source_scope_id, RuntimeStart,
};

#[test]
fn production_activity_checkpoint_and_receipt_keep_the_queried_plan_and_root() {
    for build in [native::NativeDerived::md, native::NativeDerived::lv] {
        let native = build();
        let capture = native.capture();
        let mut request = native.case.request(vec![capture.clone()]);
        request.resource_policy.readers = 4;
        request.goals = BTreeSet::from([StructureGoal::RangeRead]);
        let seed = registered_source_seed(
            &native.case.connection,
            &capture,
            &source_scope_id(&request).unwrap(),
        )
        .unwrap();
        let range =
            ByteRange::new(7331, 2 * domain::structure::NATIVE_READ_PAGE_BYTES + 37).unwrap();
        let target = TargetSelector::Block {
            view_id: seed.capability.view_id.clone(),
            range,
        };
        request.targets = vec![target.clone()];
        let cancel = Arc::new(AtomicBool::new(false));
        let selected = plan_registered_read_operations(
            &native.case.connection,
            native.case.root.path(),
            &capture.source,
            range,
            &cancel,
        )
        .unwrap();
        let expected = trace::native_bytes(&native, &[range]);
        let owner = runs::running(
            &native.case.connection,
            &request,
            "stage-a",
            "stage-a-attempt",
            "stage-a-owner",
        );
        let registry = registered_registry().unwrap();
        let submission = StructureSubmission::from_registered(&request).unwrap();
        let report = run(
            RuntimeStart {
                connection: &native.case.connection,
                case_root: native.case.root.path(),
                request: &request,
                submission: &submission,
                registry: &registry,
                owner: &owner,
                cancel: &cancel,
            },
            vec![seed],
            vec![],
        )
        .unwrap();
        assert_eq!(
            report.failed_activity_count, 0,
            "targets={:?}, failures={:?}",
            report.target_results, report.unavailable_activities
        );
        assert_eq!(report.target_results.len(), 1);
        assert_eq!(report.target_results[0].status, TargetStatus::Verified);
        let runs = StructureRunRepo::new(&native.case.connection);
        let receipts = StructureReceiptRepo::new(&native.case.connection);
        assert_eq!(report.read_plans.len(), 1);
        for (key, plan) in &report.read_plans {
            assert_eq!(plan, &selected);
            let record = runs
                .get_activity(&owner.key, &owner.attempt_id, key)
                .unwrap()
                .unwrap();
            let definition: structure_runtime::structure_runtime::ActivityDefinition =
                serde_json::from_value(record.registration.definition.clone()).unwrap();
            assert_eq!(definition.subject.target(), Some(&target));
            let receipt_id = record
                .registration
                .activity
                .output_receipt
                .as_ref()
                .unwrap();
            let checkpoint = runs
                .get_checkpoint(&owner.key, &owner.attempt_id, key, receipt_id)
                .unwrap()
                .unwrap();
            assert_eq!(
                checkpoint.payload["readPlan"],
                serde_json::to_value(&selected).unwrap()
            );
            let StoredStructureReceipt::Range(receipt) =
                receipts.get_for_run(&owner, receipt_id).unwrap().unwrap()
            else {
                panic!("range activity must retain a range receipt")
            };
            assert_eq!(
                receipt.native_trace.as_ref().unwrap().selected_plan,
                NativeReadPlanRef::from_plan(&selected).unwrap()
            );
            assert_eq!(
                receipt.output_sha256,
                infrastructure::hashing::sha256_bytes(&expected)
            );
            let counts = sealed::assert_sealed(
                &native.case.connection,
                native.case.root.path(),
                &receipt,
                &selected,
            );
            assert_eq!(counts.roots, 3);
            assert_eq!(counts.logical_leaf_bytes, range.length());
        }
    }
}

#[test]
fn tracing_policy_rejects_a_reader_that_cannot_record_its_selected_plan() {
    use source_kernel::source_runtime::verification::VerificationRequest;

    let fixture = fixture::Fixture::new();
    let bytes = b"actual raw evidence bytes";
    let capture = fixture.source("untraced-reader", bytes);
    let cancel = AtomicBool::new(false);
    let selected = plan_registered_read_operations(
        &fixture.connection,
        fixture.root.path(),
        &capture.source,
        ByteRange::new(0, bytes.len() as u64).unwrap(),
        &cancel,
    )
    .unwrap();
    let attempt = domain::structure::StructureAttemptRef {
        attempt_id: "trace-required".into(),
        owner: "trace-required-owner".into(),
    };
    let batch = sealed::batch(fixture.root.path(), &attempt);
    let demand = sealed::demand(&capture.source, bytes.len() as u64, &attempt);
    let scope = evidence_access::structure_access::acquire_registered_scope(
        &fixture.connection,
        fixture.root.path(),
        &capture.source,
    )
    .unwrap();
    let factory = evidence_access::source_runtime::open_factory_with_cancel(
        &fixture.root.path().join("untraced-reader.raw"),
        &domain::DataSourceKind::Raw,
        &cancel,
    )
    .unwrap();
    let error = batch
        .verify(
            scope,
            VerificationRequest {
                demand: &demand,
                adapter_version: "stage-a/1",
                policy_version: "stage-a/1",
                expected_sha256: None,
                fresh: false,
                selected_plan: Some(&selected),
            },
            &cancel,
            || factory.open_reader(),
        )
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::Unsupported);
    assert_eq!(batch.stats().unwrap().verified_bytes, 0);
}

#[test]
fn serial_and_pipelined_reads_seal_identical_real_bytes_and_release_resources() {
    let fixture = fixture::Fixture::new();
    let bytes = (0..3 * 1024 * 1024 + 17)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    let capture = fixture.source("pipeline", &bytes);
    let cancel = AtomicBool::new(false);
    let selected = plan_registered_read_operations(
        &fixture.connection,
        fixture.root.path(),
        &capture.source,
        ByteRange::new(0, bytes.len() as u64).unwrap(),
        &cancel,
    )
    .unwrap();
    let expected = infrastructure::hashing::sha256_bytes(&bytes);
    for (cpu, workers_busy) in [(1, false), (2, false), (2, true)] {
        let mut policy = sealed::policy();
        policy.cpu = cpu;
        let resources =
            structure_runtime::structure_runtime::run_resources::RunResources::new(&policy)
                .unwrap();
        let _scope = resources.enter();
        let held = workers_busy.then(|| {
            resources
                .pool()
                .acquire(
                    source_kernel::resource_budget::Resources {
                        workers: cpu as u64,
                        ..Default::default()
                    },
                    None,
                )
                .unwrap()
        });
        let before = resources.pool().snapshot().0;
        {
            let attempt = domain::structure::StructureAttemptRef {
                attempt_id: format!("pipeline-{cpu}-{workers_busy}"),
                owner: "pipeline-owner".into(),
            };
            let batch = sealed::batch(fixture.root.path(), &attempt);
            let proof = evidence_access::structure_access::verify_registered_access_with_plan(
                &fixture.connection,
                fixture.root.path(),
                evidence_access::structure_access::RegisteredAccessRequest {
                    demand: sealed::demand(&capture.source, bytes.len() as u64, &attempt),
                    file_id: None,
                },
                &selected,
                &batch,
                "stage-a/1",
                Some(&expected),
                true,
                &cancel,
            )
            .unwrap();
            assert_eq!(proof.receipt().output_sha256, expected);
            assert_eq!(proof.receipt().bytes_verified, bytes.len() as u64);
            assert!(proof.receipt().native_trace.is_some());
            let counts = sealed::assert_sealed(
                &fixture.connection,
                fixture.root.path(),
                proof.receipt(),
                &selected,
            );
            assert_eq!(counts.logical_leaf_bytes, bytes.len() as u64);
        }
        source_kernel::source_runtime::leaf_cache::global_leaf_cache()
            .clear_key(&fixture.case_id.0, None)
            .unwrap();
        assert_eq!(resources.pool().snapshot().0, before);
        assert!(resources.pool().snapshot().1.cpu <= cpu as u64);
        assert_eq!(
            resources.pool().snapshot().1.workers,
            if workers_busy {
                cpu as u64
            } else {
                u64::from(cpu > 1)
            }
        );
        drop(held);
        assert_eq!(
            resources.pool().snapshot().0,
            source_kernel::resource_budget::Resources::default()
        );
    }
}
