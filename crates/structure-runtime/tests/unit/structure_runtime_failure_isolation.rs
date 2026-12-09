use crate as structure_runtime;
#[path = "../support/capability_index_test_ext.rs"]
mod capability_index_test_ext;
#[path = "../support/core_runtime_fixture.rs"]
mod fixture;
#[path = "../support/structure_runtime_run.rs"]
mod runs;

use capability_index_test_ext::CapabilityIndexTestExt;
use domain::structure::{
    canonical_identity, ActivityState, ByteRange, ConflictReason, StructureGoal, TargetFailure,
    TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo,
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{atomic::AtomicBool, Arc},
};
use structure_runtime::structure_runtime::{
    frontier::{self, CapabilityIndex},
    native_discovery::{native_source_seed, register_native_discovery},
    registered_registry, run, source_scope_id, BindingContext, BindingDecision, RuntimeStart,
};

#[test]
fn a_real_probe_revision_conflict_preserves_its_consumers_and_independent_receipts() {
    let fixture = fixture::Fixture::new();
    let failed = fixture.source("changed-probe", b"the captured probe source");
    let intact_bytes = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/raw/tiny.raw"),
    )
    .unwrap();
    let intact = fixture.source("intact-probe", &intact_bytes);
    let mut request = fixture.request(vec![failed.clone(), intact.clone()]);
    request.goals.insert(StructureGoal::RangeRead);
    let scope = source_scope_id(&request).unwrap();
    let seeds = [&failed, &intact]
        .into_iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect::<Vec<_>>();
    request.targets = seeds
        .iter()
        .map(|seed| TargetSelector::Block {
            view_id: seed.capability.view_id.clone(),
            range: ByteRange::new(0, 16).unwrap(),
        })
        .collect();
    let mut registry = registered_registry().unwrap();
    register_native_discovery(&mut registry).unwrap();
    let mut index = CapabilityIndex::with_limits(16, 128).unwrap();
    for seed in &seeds {
        index.publish(seed.clone()).unwrap();
    }
    let captures = request
        .source_scope
        .iter()
        .map(|capture| {
            (
                canonical_identity("source-capture-v1", capture).unwrap(),
                capture.clone(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let context = BindingContext {
        request: &request,
        changed: &seeds[0],
        capabilities: &index,
        admitted_captures: &captures,
        source_queries: None,
    };
    let BindingDecision::Bound(probes) = registry
        .get("native-probe-physical", "probe-native-source")
        .unwrap()
        .bind(&context)
        .unwrap()
    else {
        panic!("real probe definition");
    };
    let BindingDecision::Bound(ranges) = registry
        .get("registered-source", "verify-captured-range")
        .unwrap()
        .bind(&context)
        .unwrap()
    else {
        panic!("real range definition");
    };
    assert_eq!(probes.len(), 1);
    assert_eq!(ranges.len(), 1);
    let probe_key = probes[0].key().unwrap();
    let range_key = ranges[0].key().unwrap();
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    let (_, mut current) = revisions
        .current(&failed.source.case_id, &failed.source.source_id)
        .unwrap();
    current.metadata_identity = Some("changed-probe-revision".into());
    current.metadata_identity_status = domain::structure::DigestVerification::Recorded;
    revisions
        .bind(
            &failed.source.case_id,
            &failed.source.source_id,
            &current,
            true,
        )
        .unwrap();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "probe-dependent",
        "attempt",
        "owner",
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
        seeds,
        vec![],
    )
    .unwrap();
    let probe = report
        .activities
        .iter()
        .find(|activity| activity.work_key == probe_key)
        .unwrap();
    assert_eq!(probe.state, ActivityState::Failed);
    assert_eq!(
        probe.failure,
        Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged
        })
    );
    let dependent = report
        .activities
        .iter()
        .find(|activity| activity.work_key == range_key)
        .unwrap();
    assert_eq!(dependent.state, ActivityState::Failed);
    assert_eq!(
        dependent.failure,
        Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged
        })
    );
    assert!(dependent.output_receipt.is_none());
    let independent = report
        .target_results
        .iter()
        .find(|target| target.target_id == request.targets[1].identity().unwrap())
        .unwrap();
    assert_eq!(independent.status, TargetStatus::Verified);
    let receipt =
        persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo::new(
            &fixture.connection,
        )
        .get_for_run(&owner, independent.evidence_ids.iter().next().unwrap())
        .unwrap()
        .unwrap();
    let persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt::Range(
        receipt,
    ) = receipt
    else {
        panic!("real range receipt");
    };
    assert_eq!(receipt.bytes_verified, 16);
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(&intact_bytes[..16])
    );
    let repository = StructureRunRepo::new(&fixture.connection);
    let stored = repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(stored
        .entries
        .iter()
        .any(|stored| stored.registration.activity == *dependent));
    assert_eq!(
        report
            .target_results
            .iter()
            .filter(|target| target.status == TargetStatus::Verified)
            .count(),
        1
    );
    assert!(report.target_results.iter().any(|target| target.error
        == Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged
        })));
    assert_eq!(
        request
            .source_scope
            .iter()
            .map(|capture| &capture.source.source_id)
            .collect::<BTreeSet<_>>()
            .len(),
        2
    );
}
