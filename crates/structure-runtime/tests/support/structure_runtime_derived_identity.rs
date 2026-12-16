use crate as structure_runtime;
use persistence_sqlite::CaseReadAccess as _;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::StructureAttemptRef;
use source_kernel::source_runtime::verification::VerificationBatch;
use structure_runtime::structure_runtime::{
    frontier::CapabilityIndex, registered_registry, run_resources::RunResources,
    target_control::ActivityConsumers, BindingContext, BindingDecision, ExecutionContext,
};

use super::{
    activity, capability_index_test_ext::CapabilityIndexTestExt, native::NativeDerived, request,
};

pub fn assert_stable_attempts() {
    let native = NativeDerived::md();
    let (request, seed) = request(&native, domain::structure::StructureGoal::RangeRead);
    let definition = activity(&request, &seed);
    let registry = registered_registry().unwrap();
    let reader = registry
        .get("registered-source", "verify-derived-range")
        .unwrap();
    let completion = registry
        .get("registered-source", "complete-block-target")
        .unwrap();
    let mut observed = Vec::new();
    for (attempt_id, owner) in [
        ("attempt-a", "owner-a"),
        ("attempt-b", "owner-a"),
        ("attempt-b", "owner-b"),
    ] {
        let attempt = StructureAttemptRef {
            attempt_id: attempt_id.into(),
            owner: owner.into(),
        };
        let batch = VerificationBatch::new(Some(attempt.clone())).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let resources = RunResources::new(&request.resource_policy).unwrap();
        let _resource_scope = resources.enter();
        let consumers = ActivityConsumers::direct(&definition).unwrap();
        let output = reader
            .execute(
                &definition,
                &ExecutionContext {
                    connection: native.case.connection.read(),
                    case_root: native.case.root.path(),
                    request: &request,
                    owner: &domain::structure::RunOwner {
                        key: domain::structure::RunKey {
                            case_id: request.case_id.clone(),
                            run_id: "stable-derived-attempt".into(),
                        },
                        attempt_id: attempt_id.into(),
                        owner_id: owner.into(),
                    },
                    batch: &batch,
                    input_proofs: &BTreeMap::new(),
                    cancel: &cancel,
                    resources: &resources,
                    consumers: &consumers,
                },
            )
            .unwrap();
        output.validate(&definition).unwrap();
        let receipt = output.proof.read_receipt().unwrap();
        assert_eq!(receipt.attempt, attempt);
        assert_eq!(output.proof.attempt(), &attempt);
        assert_eq!(
            batch.stats().unwrap().verified_bytes,
            receipt.bytes_verified
        );
        let entry = output.capabilities[0].clone();
        let mut inputs = CapabilityIndex::new(8).unwrap();
        inputs.publish(seed.clone()).unwrap();
        inputs.publish(entry.clone()).unwrap();
        let BindingDecision::Bound(targets) = completion
            .bind(&BindingContext {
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
                changed: &entry,
                capabilities: &inputs,
                source_queries: None,
            })
            .unwrap()
        else {
            panic!("verified native bytes must bind their completion")
        };
        assert_eq!(targets.len(), 1);
        assert!(targets[0]
            .work
            .input_capability_versions
            .contains(&entry.capability.id));
        observed.push((entry.capability, targets[0].key().unwrap(), receipt.clone()));
    }
    for pair in observed.windows(2) {
        assert_eq!(pair[0].0.id, pair[1].0.id);
        assert_eq!(pair[0].0, pair[1].0);
        assert_eq!(pair[0].1, pair[1].1);
        assert_ne!(pair[0].2.id, pair[1].2.id);
        assert_eq!(pair[0].2.ranges, pair[1].2.ranges);
        assert_eq!(pair[0].2.output_sha256, pair[1].2.output_sha256);
    }
    assert_eq!(
        observed
            .iter()
            .map(|result| &result.2.id)
            .collect::<BTreeSet<_>>()
            .len(),
        observed.len()
    );
}
