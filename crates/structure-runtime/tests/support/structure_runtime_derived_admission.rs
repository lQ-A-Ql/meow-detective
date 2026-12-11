use crate as structure_runtime;
use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    ActivityState, ConflictReason, StorageObjectVersion, StructureAttemptRef, StructureGoal,
    StructureIdentityError, TargetFailure, TargetStatus, VersionSelection,
};
use persistence_sqlite::repositories::storage_object_repo::StorageObjectRepo;
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::verification::VerificationBatch;
use structure_runtime::structure_runtime::{
    registered_registry, registered_source_seed, run, run_resources::RunResources, source_scope_id,
    target_control::ActivityConsumers, ExecutionContext, RuntimeError, RuntimeStart,
};

use super::{
    activity, capability_index_test_ext::CapabilityIndexTestExt, fixture::Fixture,
    native::NativeDerived, request, runs,
};

pub fn assert_immutable_versions_and_owner_checks() {
    let native = NativeDerived::md();
    let (request, seed) = request(&native, StructureGoal::RangeRead);
    let definition = activity(&request, &seed);
    let registry = registered_registry().unwrap();
    let handler = registry
        .get("registered-source", "verify-derived-range")
        .unwrap();
    let batch = VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: "attempt".into(),
        owner: "owner".into(),
    }))
    .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let resources = RunResources::new(&request.resource_policy).unwrap();
    let _resource_scope = resources.enter();
    let consumers = ActivityConsumers::direct(&definition).unwrap();
    let owner = domain::structure::RunOwner {
        key: domain::structure::RunKey {
            case_id: request.case_id.clone(),
            run_id: "derived-admission".into(),
        },
        attempt_id: "attempt".into(),
        owner_id: "owner".into(),
    };
    let mut context = ExecutionContext {
        connection: &native.case.connection,
        case_root: native.case.root.path(),
        request: &request,
        owner: &owner,
        batch: &batch,
        input_proofs: &BTreeMap::new(),
        cancel: &cancel,
        resources: &resources,
        consumers: &consumers,
    };
    for (attempt_id, owner_id) in [("another-attempt", "owner"), ("attempt", "another-owner")] {
        let invalid = domain::structure::RunOwner {
            attempt_id: attempt_id.into(),
            owner_id: owner_id.into(),
            ..owner.clone()
        };
        assert!(handler
            .execute(
                &definition,
                &ExecutionContext {
                    owner: &invalid,
                    ..context
                },
            )
            .is_err());
    }
    let mut changed = request.clone();
    changed.version_selection = VersionSelection::Exact {
        view_id: "unavailable-native-view".into(),
    };
    context.request = &changed;
    assert!(matches!(
        handler.execute(&definition, &context),
        Err(RuntimeError::Target(TargetFailure::Conflicted {
            reason: ConflictReason::NativeVersion
        }))
    ));
    context.request = &request;
    assert_eq!(batch.stats().unwrap().verified_bytes, 0);
    let version = assert_immutable_record(&native);
    assert_eq!(
        StorageObjectRepo::new(&native.case.connection)
            .version_for_source(&native.case.case_id.0, &native.source.id.0)
            .unwrap()
            .unwrap(),
        version
    );
    let output = handler.execute(&definition, &context).unwrap();
    output.validate(&definition).unwrap();
    let receipt = output.proof.read_receipt().unwrap();
    assert_eq!(receipt.adapter_version, version.adapter_version);
    assert_eq!(receipt.attempt.attempt_id, "attempt");
    assert_eq!(receipt.attempt.owner, "owner");
    let domain::structure::TargetSelector::Block { range, .. } = &request.targets[0] else {
        panic!("native derived admission uses a block target");
    };
    assert_eq!(receipt.bytes_verified, range.length());
    assert_eq!(
        batch.stats().unwrap().verified_bytes,
        receipt.bytes_verified
    );
}

fn assert_immutable_record(native: &NativeDerived) -> StorageObjectVersion {
    let repo = StorageObjectRepo::new(&native.case.connection);
    let version = repo
        .version_for_source(&native.case.case_id.0, &native.source.id.0)
        .unwrap()
        .unwrap();
    let update = native.case.connection.execute(
        "UPDATE storage_object_versions SET adapter_version='unknown-native-adapter' WHERE id=?1",
        [&version.id.0],
    );
    assert!(matches!(update,
        Err(rusqlite::Error::SqliteFailure(error, _))
            if error.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER));
    assert_eq!(
        repo.version_by_id(&native.case.case_id.0, &version.id.0)
            .unwrap()
            .unwrap(),
        version
    );
    let mut replacement = version.clone();
    replacement.adapter_version = "unknown-native-adapter".into();
    assert!(matches!(
        repo.bind_version(&native.case.case_id.0, &replacement),
        Err(persistence_sqlite::DbError::System(_))
    ));
    assert!(matches!(
        StorageObjectVersion::new(
            version.native_object_id.clone(),
            version.acquisition_ids.clone(),
            version.owner_source_id.clone(),
            version.derived_source_id.clone(),
            String::new(),
            version.policy_version.clone(),
            version.mapping_sha256.clone(),
            version.parent_source_revisions.clone(),
            version.native_versions.clone(),
            version.consistency,
            version.version_kind,
        ),
        Err(StructureIdentityError::EmptyField {
            field: "storage_object_version"
        })
    ));
    assert_eq!(
        repo.versions_for_source(&native.case.case_id.0, &native.source.id.0)
            .unwrap(),
        vec![version.clone()]
    );
    version
}

pub fn assert_raw_source_execution() {
    let fixture = Fixture::new();
    let bytes = b"Actual RAW content retained independently of the native derived block views";
    let capture = fixture.source("independent-raw", bytes);
    let request = fixture.request(vec![capture.clone()]);
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let registry = registered_registry().unwrap();
    let batch = VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: "raw-attempt".into(),
        owner: "raw-owner".into(),
    }))
    .unwrap();
    let selected = {
        let mut inputs =
            structure_runtime::structure_runtime::frontier::CapabilityIndex::new(8).unwrap();
        inputs.publish(seed.clone()).unwrap();
        let handler = registry
            .get("registered-source", "verify-captured-range")
            .unwrap();
        let structure_runtime::structure_runtime::BindingDecision::Bound(definitions) = handler
            .bind(&structure_runtime::structure_runtime::BindingContext {
                request: &request,
                admitted_captures: &request
                    .source_scope
                    .iter()
                    .map(|capture| {
                        (
                            domain::structure::canonical_identity("source-capture-v1", capture)
                                .unwrap(),
                            capture.clone(),
                        )
                    })
                    .collect(),
                changed: &seed,
                capabilities: &inputs,
                source_queries: None,
            })
            .unwrap()
        else {
            panic!("registered RAW source must bind its actual bytes")
        };
        assert_eq!(definitions.len(), 1);
        let resources = RunResources::new(&request.resource_policy).unwrap();
        let _resource_scope = resources.enter();
        let consumers = ActivityConsumers::direct(&definitions[0]).unwrap();
        let output = handler
            .execute(
                &definitions[0],
                &ExecutionContext {
                    connection: &fixture.connection,
                    case_root: fixture.root.path(),
                    request: &request,
                    owner: &domain::structure::RunOwner {
                        key: domain::structure::RunKey {
                            case_id: request.case_id.clone(),
                            run_id: "raw-deep-verification".into(),
                        },
                        attempt_id: "raw-attempt".into(),
                        owner_id: "raw-owner".into(),
                    },
                    batch: &batch,
                    input_proofs: &BTreeMap::new(),
                    cancel: &Arc::new(AtomicBool::new(false)),
                    resources: &resources,
                    consumers: &consumers,
                },
            )
            .unwrap();
        output.validate(&definitions[0]).unwrap();
        let receipt = output.proof.read_receipt().unwrap();
        assert_eq!(receipt.output_sha256, hex::encode(Sha256::digest(bytes)));
        assert_eq!(receipt.bytes_verified, bytes.len() as u64);
        assert_eq!(receipt.dependency_revisions, vec![capture.source.clone()]);
        assert_eq!(receipt.attempt.owner, "raw-owner");
        assert_eq!(receipt.attempt.attempt_id, "raw-attempt");
        let selected = output.read_plan.as_ref().unwrap();
        selected.validate().unwrap();
        let [operation] = selected.operations.as_slice() else {
            panic!("registered RAW range must contain one physical read");
        };
        let domain::structure::ReadOperation::ReadBackingRange { backing, range } =
            &operation.operation
        else {
            panic!("registered RAW range must reference its actual backing");
        };
        assert_eq!(backing.capture, capture);
        assert_eq!(range.start(), 0);
        assert_eq!(range.length(), bytes.len() as u64);
        let control = persistence_source::control::open_registered_source_db_read_only(
            &fixture.connection,
            fixture.root.path(),
            &domain::DataSourceId(capture.source.source_id.clone()),
        )
        .unwrap();
        let binding =
            persistence_source::repositories::physical_content_repo::read_physical_content_binding(
                &control,
                &capture.source,
            )
            .unwrap();
        assert_eq!(
            output.capabilities[0].capability.integrity,
            domain::structure::CapabilityIntegrity::ContentVerified {
                manifest_sha256: binding.manifest_sha256,
                content_sha256: hex::encode(Sha256::digest(bytes)),
            }
        );
        selected.clone()
    };
    drop(batch);
    let owner = runs::running(
        &fixture.connection,
        &request,
        "raw-run",
        "raw-attempt",
        "raw-owner",
    );
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(report.activities.len(), 2);
    assert!(report
        .activities
        .iter()
        .all(|record| record.state == ActivityState::Succeeded));
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    assert_eq!(report.read_plans.len(), 1);
    assert_eq!(report.read_plans.values().next(), Some(&selected));
    let path = fixture.root.path().join("independent-raw.raw");
    std::fs::remove_file(&path).unwrap();
    assert!(!path.exists());
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
}
