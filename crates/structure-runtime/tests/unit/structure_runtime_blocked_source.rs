use super::{fixture::Fixture, publish, runs};
use crate::structure_runtime::{
    coordinator::Coordinator,
    frontier::{CapabilityIndex, Frontier, PendingBindings},
    registered_registry, registered_source_seed,
    run_resources::RunResources,
    source_scope_id, ActivityDag, ExecutionContext, RuntimeStart,
};
use domain::structure::{
    canonical_identity, ActivityState, ConflictReason, StructureAttemptRef, StructureSubmission,
    TargetFailure, TargetStatus,
};
use source_kernel::source_runtime::verification::VerificationBatch;
use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

#[test]
fn an_actual_unavailable_parent_blocks_its_registered_successor_and_retains_independent_work() {
    let fixture = Fixture::new();
    let first = fixture.source(
        "failed-parent",
        b"real acquired source for the required successor",
    );
    let other_bytes = b"independent acquired source for continued work";
    let other = fixture.source("independent-parent", other_bytes);
    let request = fixture.request(vec![first.clone(), other.clone()]);
    let scope = source_scope_id(&request).unwrap();
    let seeds = [&first, &other]
        .into_iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect::<Vec<_>>();
    let registry = registered_registry().unwrap();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "blocked-real-successor",
        "attempt",
        "owner",
    );
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let resources = Arc::new(RunResources::new(&request.resource_policy).unwrap());
    let _resource_scope = resources.enter();
    let projection_memory = resources.projection_memory(&cancel).unwrap();
    let mut runtime = Coordinator {
        recovery: Default::default(),
        report_identity: crate::structure_runtime::goal_requirements::RequestIdentity::new(
            &request,
        )
        .unwrap(),
        start: RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            submission: &submission,
            registry: &registry,
            owner: &owner,
            cancel: &cancel,
        },
        scope_id: scope,
        activity_run_id: owner.activity_run_id().unwrap(),
        authorized_captures: request
            .source_scope
            .iter()
            .map(|capture| {
                (
                    canonical_identity("source-capture-v1", capture).unwrap(),
                    capture.clone(),
                )
            })
            .collect(),
        batch: Arc::new(
            VerificationBatch::new(Some(StructureAttemptRef {
                attempt_id: owner.attempt_id.clone(),
                owner: owner.owner_id.clone(),
            }))
            .unwrap(),
        ),
        dag: ActivityDag::new(32, 128).unwrap(),
        capabilities: CapabilityIndex::with_limits(32, 256).unwrap(),
        frontier: Frontier::new(32).unwrap(),
        pending: PendingBindings::with_limits(32, 256).unwrap(),
        waiting: BTreeMap::new(),
        proofs: BTreeMap::new(),
        states: BTreeMap::new(),
        publishing: Default::default(),
        results: BTreeMap::new(),
        readiness: Default::default(),
        analysis_results: BTreeMap::new(),
        native_results: BTreeMap::new(),
        read_plans: BTreeMap::new(),
        target_control: crate::structure_runtime::target_control::RuntimeTargetControl::new(
            &fixture.connection,
            &owner,
            &request,
            &submission,
        )
        .unwrap(),
        resources,
        projection:
            persistence_sqlite::repositories::evidence_lineage_repo::ProjectionSession::new(
                &fixture.connection,
                &fixture.case_id.0,
                request.resource_policy.active_work_items as usize,
                request.resource_policy.page_bytes as usize,
            )
            .unwrap(),
        _projection_memory: projection_memory,
    };
    publish(&mut runtime, &seeds);
    runtime.discover(&seeds[0].capability.id).unwrap();
    let parent = runtime.dag.definitions().next().unwrap().0.clone();
    let definition = runtime.prepare_activity(&parent).unwrap();
    let permit = runtime.resources.try_activity(&cancel).unwrap();
    let consumers = runtime.target_control.consumers(&parent).unwrap();
    let output = {
        let _scope = permit.pool().enter();
        registry
            .get("registered-source", "verify-captured-range")
            .unwrap()
            .execute(
                &definition,
                &ExecutionContext {
                    connection: &fixture.connection,
                    case_root: fixture.root.path(),
                    request: &request,
                    owner: &owner,
                    batch: &runtime.batch,
                    input_proofs: &BTreeMap::new(),
                    cancel: &cancel,
                    resources: &runtime.resources,
                    consumers: &consumers,
                },
            )
            .unwrap()
    };
    let capability = output.capabilities[0].clone();
    let preparation = {
        let _scope = permit.pool().enter();
        crate::structure_runtime::workers::PreparedCompletion {
            checkpoint: crate::structure_runtime::stored_output::prepare(
                &fixture.connection,
                fixture.root.path(),
                &output,
            )
            .unwrap(),
            lineage: crate::structure_runtime::lineage_completion::prepare_output(
                &fixture.connection,
                fixture.root.path(),
                &owner,
                &definition,
                &output,
                &request.resource_policy,
                &cancel,
            )
            .unwrap(),
        }
    };
    let mut publication = Some(
        runtime
            .complete(&parent, &definition, output, permit, preparation)
            .unwrap(),
    );
    while publication.is_some() {
        assert!(runtime
            .advance_publication(&mut publication)
            .unwrap()
            .is_none());
    }
    runtime.discover(&capability.capability.id).unwrap();
    let successor = runtime
        .dag
        .definitions()
        .find(|(_, definition)| definition.work.operation_id == "complete-block-target")
        .unwrap()
        .0
        .clone();
    assert_eq!(runtime.states[&successor], ActivityState::Pending);
    source_kernel::source_runtime::invalidate_source(
        &first.source.case_id,
        &first.source.source_id,
    );
    let error = runtime.proofs[&parent].validate().unwrap_err();
    let failure = crate::structure_runtime::classify_input_error(&error).unwrap();
    assert_eq!(
        failure,
        TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged
        }
    );
    runtime.target_control.record_unavailable(&parent, failure);
    runtime
        .block_unavailable_inputs(&[successor.clone()].into_iter().collect())
        .unwrap();
    runtime.drive().unwrap();
    let report = runtime.report().unwrap();
    let required = report
        .activities
        .iter()
        .find(|activity| activity.work_key == successor)
        .unwrap();
    assert_eq!(required.state, ActivityState::Blocked);
    assert_eq!(
        required.failure,
        Some(TargetFailure::RequiredDependencyFailed)
    );
    assert!(required.output_receipt.is_none());
    let historical = report
        .activities
        .iter()
        .find(|activity| activity.work_key == parent)
        .unwrap();
    assert_eq!(historical.state, ActivityState::Succeeded);
    assert!(historical.output_receipt.is_some());
    let independent = report
        .target_results
        .iter()
        .find(|target| target.status == TargetStatus::Verified)
        .unwrap();
    let stored =
        persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo::new(
            &fixture.connection,
        )
        .get_for_run(&owner, independent.evidence_ids.iter().next().unwrap())
        .unwrap()
        .unwrap();
    let persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt::Range(
        receipt,
    ) = stored
    else {
        panic!("independent range receipt");
    };
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(other_bytes)
    );
    let saved = persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
        &fixture.connection,
    )
    .get_activity(&owner.key, &owner.attempt_id, &successor)
    .unwrap()
    .unwrap();
    assert_eq!(saved.registration.activity, *required);
}
