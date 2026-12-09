#[path = "../support/capability_index_test_ext.rs"]
mod capability_index_test_ext;
#[path = "../support/core_runtime_fixture.rs"]
mod fixture;

use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

use capability_index_test_ext::CapabilityIndexTestExt;
use domain::structure::{
    ByteRange, ByteRangeSet, ReadDemand, ReadIntent, ReadVerification, SourceCaptureRef,
    StructureRequest,
};
use evidence_access::structure_access::{verify_registered_access, RegisteredAccessRequest};
use source_kernel::source_runtime::verification::VerificationBatch;

use crate::structure_runtime::{
    frontier::{self, CapabilityIndex},
    registered_registry, registered_source_seed,
    run_resources::RunResources,
    source_scope_id,
    target_control::ActivityConsumers,
    ActivityProof, BindingContext, BindingDecision, ExecutionContext, RuntimeError,
};

use fixture::Fixture;

fn with_context(
    fixture: &Fixture,
    request: &StructureRequest,
    proofs: &BTreeMap<String, Arc<ActivityProof>>,
    inspect: impl FnOnce(&ExecutionContext<'_>),
) {
    let registry = registered_registry().unwrap();
    let capture = &request.source_scope[0];
    let seed = registered_source_seed(
        &fixture.connection,
        capture,
        &source_scope_id(request).unwrap(),
    )
    .unwrap();
    let mut capabilities = CapabilityIndex::new(8).unwrap();
    capabilities.publish(seed.clone()).unwrap();
    let captures = BTreeMap::from([(
        domain::structure::canonical_identity("source-capture-v1", capture).unwrap(),
        capture.clone(),
    )]);
    let BindingDecision::Bound(definitions) = registry
        .get("registered-source", "verify-captured-range")
        .unwrap()
        .bind(&BindingContext {
            request,
            changed: &seed,
            capabilities: &capabilities,
            admitted_captures: &captures,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("the actual registered range must bind");
    };
    let consumers = ActivityConsumers::direct(&definitions[0]).unwrap();
    let batch = VerificationBatch::new(None).unwrap();
    let resources = RunResources::new(&request.resource_policy).unwrap();
    let _resource_scope = resources.enter();
    let cancel = Arc::new(AtomicBool::new(false));
    inspect(&ExecutionContext {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        request,
        owner: &domain::structure::RunOwner {
            key: domain::structure::RunKey {
                case_id: request.case_id.clone(),
                run_id: "analysis-source".into(),
            },
            attempt_id: "analysis-source-attempt".into(),
            owner_id: "analysis-source-owner".into(),
        },
        batch: &batch,
        input_proofs: proofs,
        cancel: &cancel,
        resources: &resources,
        consumers: &consumers,
    });
}

fn read_proof(fixture: &Fixture, capture: &SourceCaptureRef) -> Arc<ActivityProof> {
    let size = persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
        &fixture.connection,
    )
    .current(&capture.source.case_id, &capture.source.source_id)
    .unwrap()
    .1
    .logical_size;
    let request = fixture.request(vec![capture.clone()]);
    let demand = ReadDemand::new(
        capture.source.clone(),
        format!(
            "source-revision:{}:{}",
            capture.source.source_id, capture.source.revision
        ),
        ReadIntent::ContentRead,
        ByteRangeSet::new(size, [ByteRange::new(0, size).unwrap()]).unwrap(),
        request.resource_policy.priority,
        None,
        true,
        vec!["analysis-source-input".into()],
        ReadVerification::ContentDigest,
    )
    .unwrap();
    let proof = verify_registered_access(
        &fixture.connection,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand,
            file_id: None,
        },
        &VerificationBatch::new(None).unwrap(),
        "registered-source/1",
        None,
        false,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(proof.receipt().bytes_verified, size);
    Arc::new(ActivityProof::Range(proof))
}

#[test]
fn an_analysis_source_requires_its_root_scope_or_an_actual_input_proof() {
    let fixture = Fixture::new();
    let root = fixture.source("analysis-root", b"original authorized source");
    let published = fixture.source("analysis-published", b"actual published input bytes");
    let unrelated = fixture.source("analysis-unrelated", b"independent acquired bytes");
    let request = fixture.request(vec![root.clone()]);
    with_context(&fixture, &request, &BTreeMap::new(), |context| {
        super::validate(context, &root.source).unwrap();
        assert!(matches!(
            super::validate(context, &published.source),
            Err(RuntimeError::InvalidDefinition)
        ));
    });
    let proofs = BTreeMap::from([("published-input".into(), read_proof(&fixture, &published))]);
    with_context(&fixture, &request, &proofs, |context| {
        super::validate(context, &published.source).unwrap();
        assert!(matches!(
            super::validate(context, &unrelated.source),
            Err(RuntimeError::InvalidDefinition)
        ));
    });
}

#[test]
fn a_revoked_published_input_cannot_authorize_a_new_analysis() {
    let fixture = Fixture::new();
    let root = fixture.source("retained-root", b"retained acquired bytes");
    let published = fixture.source("revoked-published", b"actual proof input bytes");
    let proofs = BTreeMap::from([("published-input".into(), read_proof(&fixture, &published))]);
    source_kernel::source_runtime::invalidate_source(
        &published.source.case_id,
        &published.source.source_id,
    );
    let request = fixture.request(vec![root.clone()]);
    with_context(&fixture, &request, &proofs, |context| {
        assert!(super::validate(context, &published.source).is_err());
        super::validate(context, &root.source).unwrap();
    });
}
use crate as structure_runtime;
