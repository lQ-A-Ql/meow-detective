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
use persistence_sqlite::repositories::ProjectionState;
use persistence_sqlite::CaseReadAccess as _;
use source_kernel::source_runtime::VerificationBatch;
use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

#[test]
fn an_actual_unavailable_parent_blocks_its_registered_successor_and_retains_independent_work() {
    let mut fixture = Fixture::new();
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
    let target_control = crate::structure_runtime::target_control::RuntimeTargetControl::new(
        &fixture.connection,
        &owner,
        &request,
        &submission,
    )
    .unwrap();
    let projection = persistence_sqlite::repositories::ProjectionSession::new(
        &fixture.connection,
        &fixture.case_id.0,
        request.resource_policy.active_work_items as usize,
        request.resource_policy.page_bytes as usize,
    )
    .unwrap();
    let mut runtime = Coordinator {
        recovery: Default::default(),
        report_identity: crate::structure_runtime::goal_requirements::RequestIdentity::new(
            &request,
        )
        .unwrap(),
        start: RuntimeStart {
            connection: &mut fixture.connection,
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
        target_control,
        resources,
        projection,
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
                    connection: runtime.start.connection.read(),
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
                &runtime.start.connection.read(),
                fixture.root.path(),
                &output,
            )
            .unwrap(),
            lineage: crate::structure_runtime::lineage_completion::prepare_output(
                &runtime.start.connection.read(),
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
            .advance_publication(&mut publication, false, false)
            .unwrap()
            .1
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
    let stored = persistence_sqlite::repositories::StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(&owner, independent.evidence_ids.iter().next().unwrap())
        .unwrap()
        .unwrap();
    let persistence_sqlite::repositories::StoredStructureReceipt::Range(receipt) = stored else {
        panic!("independent range receipt");
    };
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(other_bytes)
    );
    let saved = persistence_sqlite::repositories::StructureRunRepo::new(&fixture.connection)
        .get_activity(&owner.key, &owner.attempt_id, &successor)
        .unwrap()
        .unwrap();
    assert_eq!(saved.registration.activity, *required);
}

#[test]
fn pending_canonical_publication_defers_sibling_cpu_without_losing_progress() {
    assert_canonical_publication_defers_sibling_cpu(false);
}

#[test]
fn recovered_canonical_publication_defers_sibling_cpu_without_losing_progress() {
    assert_canonical_publication_defers_sibling_cpu(true);
}

fn assert_canonical_publication_defers_sibling_cpu(recover: bool) {
    use persistence_sqlite::repositories::EvidenceLineageRepo;
    use persistence_sqlite::repositories::LedgerRepo;
    use persistence_sqlite::test_fixtures::canonical_lineage_snapshot;
    use persistence_sqlite::test_fixtures::runtime_rows;
    use source_kernel::resources::Resources;

    let mut fixture = Fixture::new();
    let capture = fixture.source(
        "pending-cpu-source",
        b"immutable bytes for canonical publication contention",
    );
    let mut request = fixture.request(vec![capture]);
    request.resource_policy.cpu = 1;
    request.resource_policy.page_rows = 1;
    let capture = request.source_scope[0].clone();
    let scope = source_scope_id(&request).unwrap();
    let seeds = [&capture]
        .into_iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect::<Vec<_>>();
    let registry = registered_registry().unwrap();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "pending-sibling-cpu",
        "attempt",
        "owner",
    );
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let resources = Arc::new(RunResources::new(&request.resource_policy).unwrap());
    let _resource_scope = resources.enter();
    let projection_memory = resources.projection_memory(&cancel).unwrap();
    let target_control = crate::structure_runtime::target_control::RuntimeTargetControl::new(
        &fixture.connection,
        &owner,
        &request,
        &submission,
    )
    .unwrap();
    let projection = persistence_sqlite::repositories::ProjectionSession::new(
        &fixture.connection,
        &fixture.case_id.0,
        request.resource_policy.active_work_items as usize,
        request.resource_policy.page_bytes as usize,
    )
    .unwrap();
    let mut runtime = Coordinator {
        recovery: Default::default(),
        report_identity: crate::structure_runtime::goal_requirements::RequestIdentity::new(
            &request,
        )
        .unwrap(),
        start: RuntimeStart {
            connection: &mut fixture.connection,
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
        target_control,
        resources,
        projection,
        _projection_memory: projection_memory,
    };
    publish(&mut runtime, &seeds);
    runtime.discover(&seeds[0].capability.id).unwrap();
    let key = runtime.dag.definitions().next().unwrap().0.clone();
    let definition = runtime.prepare_activity(&key).unwrap();
    let permit = runtime.resources.try_activity(&cancel).unwrap();
    let consumers = runtime.target_control.consumers(&key).unwrap();
    let output = {
        let _scope = permit.pool().enter();
        registry
            .get("registered-source", "verify-captured-range")
            .unwrap()
            .execute(
                &definition,
                &ExecutionContext {
                    connection: runtime.start.connection.read(),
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
    let capability_id = output.capabilities[0].capability.id.clone();
    let receipt_id = output.proof.id().to_owned();
    let preparation = {
        let _scope = permit.pool().enter();
        crate::structure_runtime::workers::PreparedCompletion {
            checkpoint: crate::structure_runtime::stored_output::prepare(
                &runtime.start.connection.read(),
                fixture.root.path(),
                &output,
            )
            .unwrap(),
            lineage: crate::structure_runtime::lineage_completion::prepare_output(
                &runtime.start.connection.read(),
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
    let checkpoint = preparation.lineage.as_ref().unwrap().checkpoint().unwrap();
    let page_count = preparation.lineage.as_ref().unwrap().manifest().page_count;
    let fact_count = preparation.lineage.as_ref().unwrap().manifest().fact_count;
    let mut pending = Some(
        runtime
            .complete(&key, &definition, output, permit, preparation)
            .unwrap(),
    );
    if recover {
        drop(pending.take().unwrap());
        runtime.recovery =
            crate::structure_runtime::lineage_recovery::LineageRecovery::new(&runtime.start)
                .unwrap();
        runtime.admit_recovery(&mut Default::default(), 0).unwrap();
        assert_eq!(runtime.recovery.resident(), 1);

        let sibling = runtime.resources.try_activity(&cancel).unwrap();
        let sibling_cpu = sibling
            .pool()
            .try_acquire(
                Resources {
                    cpu: 1,
                    ..Default::default()
                },
                Some(&cancel),
            )
            .unwrap();
        let repo = |connection: &persistence_sqlite::CaseWriteSession| {
            EvidenceLineageRepo::new(connection)
                .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)
                .unwrap()
                .unwrap()
        };
        let before = canonical_lineage_snapshot(&*runtime.start.connection).unwrap();
        let first = runtime.advance_recovery(false, false);
        let claimed = repo(runtime.start.connection);
        assert_eq!(claimed.progress.completed_items, 0);
        assert_eq!(claimed.state, ProjectionState::Pending);
        assert!(claimed.claim.is_none());
        assert!(claimed.lease_until_ms.is_none());
        assert!(claimed.progress.cursor.is_none());
        assert!(!first.unwrap());
        assert!(!runtime.advance_recovery(false, false).unwrap());
        assert_eq!(repo(runtime.start.connection), claimed);
        assert_eq!(
            canonical_lineage_snapshot(&*runtime.start.connection).unwrap(),
            before
        );
        assert!(runtime.publishing.contains(&key));
        assert_eq!(runtime.recovery.resident(), 1);

        drop(sibling_cpu);
        drop(sibling);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while runtime.recovery.resident() != 0 && std::time::Instant::now() < deadline {
            if !runtime.advance_recovery(false, false).unwrap() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        assert_eq!(runtime.recovery.resident(), 0);
        assert!(!runtime.publishing.contains(&key));
        assert!(runtime.capabilities.get(&capability_id).unwrap().is_some());
        assert_eq!(runtime.proofs[&key].id(), receipt_id);
        let completed = repo(runtime.start.connection);
        assert_eq!(completed.progress.completed_items, page_count);
        assert_eq!(completed.state, ProjectionState::Completed);
        assert_eq!(completed.claim.unwrap().attempt_number, 1);
        assert!(completed.lease_until_ms.is_none());
        assert!(completed.progress.cursor.is_none());
        assert_eq!(
            persistence_sqlite::test_fixtures::canonical_fact_count(&*runtime.start.connection)
                .unwrap(),
            fact_count as i64
        );
        assert_eq!(runtime.resources.pool().snapshot().0.cpu, 0);
        return;
    }
    let pending_identity = &**pending.as_ref().unwrap() as *const _;
    let capabilities_before = runtime.capabilities.len();
    let proofs_before = runtime.proofs.len();
    let rows_before = runtime_rows(&*runtime.start.connection).unwrap();
    let facts_before = canonical_lineage_snapshot(&*runtime.start.connection).unwrap();

    let sibling = runtime.resources.try_activity(&cancel).unwrap();
    let sibling_cpu = sibling
        .pool()
        .try_acquire(
            Resources {
                cpu: 1,
                ..Default::default()
            },
            Some(&cancel),
        )
        .unwrap();
    assert_eq!(runtime.resources.pool().snapshot().0.cpu, 1);
    let first = runtime.advance_test_canonical(&mut pending);
    let claimed = EvidenceLineageRepo::new(&*runtime.start.connection)
        .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(claimed.progress.completed_items, 0);
    assert!(claimed.progress.cursor.is_none());
    assert_eq!(claimed.state, ProjectionState::Pending);
    assert!(claimed.claim.is_none());
    assert!(claimed.lease_until_ms.is_none());
    let second = runtime.advance_test_canonical(&mut pending);
    assert_eq!(&**pending.as_ref().unwrap() as *const _, pending_identity);
    assert_eq!(pending.as_ref().unwrap().key, key);
    assert_eq!(runtime.capabilities.len(), capabilities_before);
    assert_eq!(runtime.proofs.len(), proofs_before);
    assert!(!runtime.start.connection.in_transaction());
    assert_eq!(
        runtime_rows(&*runtime.start.connection).unwrap(),
        rows_before
    );
    assert_eq!(
        canonical_lineage_snapshot(&*runtime.start.connection).unwrap(),
        facts_before
    );
    assert_eq!(
        EvidenceLineageRepo::new(&*runtime.start.connection)
            .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)
            .unwrap()
            .unwrap(),
        claimed
    );
    assert!(
        matches!(first, Ok(false)),
        "pending canonical CPU admission must defer; error: {}",
        first
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default()
    );
    assert!(
        matches!(second, Ok(false)),
        "repeated busy admission must defer; error: {}",
        second
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default()
    );

    drop(sibling_cpu);
    drop(sibling);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while pending.is_some() && std::time::Instant::now() < deadline {
        if !runtime.advance_test_canonical(&mut pending).unwrap() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    assert!(pending.is_none());
    assert!(runtime.capabilities.get(&capability_id).unwrap().is_some());
    assert_eq!(runtime.proofs[&key].id(), receipt_id);
    let completed = EvidenceLineageRepo::new(&*runtime.start.connection)
        .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(completed.progress.completed_items, page_count);
    assert!(completed.progress.cursor.is_none());
    assert_eq!(completed.state, ProjectionState::Completed);
    assert_eq!(completed.claim.unwrap().attempt_number, 1);
    assert!(completed.lease_until_ms.is_none());
    assert_eq!(
        persistence_sqlite::test_fixtures::canonical_fact_count(&*runtime.start.connection)
            .unwrap(),
        fact_count as i64
    );
    assert!(
        LedgerRepo::new(&*runtime.start.connection)
            .verify(Some(&request.case_id))
            .unwrap()
            .valid
    );
    let released_rows = runtime_rows(&*runtime.start.connection).unwrap();
    assert!(runtime
        .advance_publication(&mut pending, false, false)
        .is_err());
    assert_eq!(
        runtime_rows(&*runtime.start.connection).unwrap(),
        released_rows
    );
    assert_eq!(runtime.resources.pool().snapshot().0.cpu, 0);
}
