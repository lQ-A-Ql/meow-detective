use super::publish;
use crate::{
    structure_runtime::{
        analysis_source_seeds,
        coordinator::Coordinator,
        frontier::{CapabilityIndex, Frontier, PendingBindings},
        goal_requirements::register_requested_analysis,
        native_processing::NativeProcessingSettings,
        run_resources::RunResources,
        source_scope_id, ActivityDag, BindingContext, BindingDecision, ExecutableRegistry,
        ExecutionContext, LayerAnalysisProfile, RuntimeStart,
    },
    tests::catalog_fixture::Fixture,
};
use domain::structure::{
    canonical_identity, ActivityState, StructureAttemptRef, StructureGoal, StructureSubmission,
};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseReadAccess as _;
use source_kernel::source_runtime::VerificationBatch;
use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

#[test]
fn retiring_actual_metadata_keeps_explicit_namespace_support_after_all_native_retirements() {
    assert_metadata_retirement();
}

fn assert_metadata_retirement() {
    let mut fixture = Fixture::new();
    let input = fixture.observed_directory_with_files("retired-explicit-kubernetes", &[
        ("home/analyst/.bash_history", b"whoami\n"),
        ("etc/kubernetes/manifests/kube-apiserver.yaml", b"apiVersion: v1\nkind: Pod\nmetadata:\n  name: kube-apiserver\nspec:\n  containers:\n    - name: apiserver\n      image: registry.k8s.io/kube-apiserver:v1.31.0\n"),
    ]);
    let (namespace, mut target, _) = fixture.namespace_targets(&input);
    let mut request = fixture.request(vec![input.capture.clone()]);
    request.goals.remove(&StructureGoal::Inventory);
    request.goals.insert(StructureGoal::NamespaceQuery);
    request.goals.insert(StructureGoal::Analyze);
    request.analysis_profiles.insert("native-import".into());
    request.resource_policy.active_work_items = 2;
    request.resource_policy.page_rows = 1;
    let domain::structure::TargetSelector::Namespace { query, .. } = &mut target else {
        panic!("actual full namespace");
    };
    query.page_size = 1;
    request.targets = vec![target.clone()];
    let consumer = target.identity().unwrap();
    let scope = source_scope_id(&request).unwrap();
    let mut seeds = vec![namespace];
    seeds.extend(
        analysis_source_seeds(
            &fixture.connection,
            fixture.root.path(),
            &input.capture,
            &scope,
            LayerAnalysisProfile::KubernetesMetadata,
            &input.capture.source.source_id,
        )
        .unwrap(),
    );
    let mut registry = ExecutableRegistry::new(32).unwrap();
    register_requested_analysis(
        &mut registry,
        &request.goals,
        &request.analysis_profiles,
        vec![],
        NativeProcessingSettings {
            analysis_mode: import_core::processing::ImportAnalysisMode::MetadataOnly,
            max_workers: Some(1),
            projection_policy: Default::default(),
        },
        Default::default(),
        None,
    )
    .unwrap();
    let owner = fixture.running(&request, "retired-explicit-metadata");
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
    let namespace_id = seeds[0].capability.id.clone();
    let metadata = bind_actual(
        &runtime,
        "kubernetes-metadata",
        "analyze-published-native-state",
        &seeds[1],
    );
    let metadata_key = metadata.key().unwrap();
    assert_qualified_metadata_negatives(&runtime, &metadata, &target, &seeds);
    runtime.insert(vec![metadata.clone()]).unwrap();
    let mut definition = bind_actual(&runtime, "native-processing", "process-platform", &seeds[0]);
    runtime.insert(vec![definition.clone()]).unwrap();
    // These exact initial capabilities have already been bound above. Consume their
    // discovery queue through its ordinary API, preserving capabilities and demand.
    while runtime.frontier.pop().is_some() {}
    for (operation, next_role) in [
        (
            "process-platform",
            Some(("process-graph", "native-processing-graph-input")),
        ),
        (
            "process-graph",
            Some(("process-artifacts", "native-processing-analysis-input")),
        ),
        (
            "process-artifacts",
            Some(("process-timeline", "native-processing-timeline-input")),
        ),
        (
            "process-timeline",
            Some(("process-search", "native-processing-search-input")),
        ),
        ("process-search", None),
    ] {
        assert_eq!(definition.work.operation_id, operation);
        let key = definition.key().unwrap();
        runtime.prepare_activity(&key).unwrap();
        publish_actual_metadata_output(&mut runtime, &key, &definition);
        assert_eq!(runtime.states[&key], ActivityState::Succeeded);
        let next = next_role.map(|(next_operation, role)| {
            let entry = runtime
                .capabilities
                .entries()
                .find(|entry| entry.native_roles.contains(role))
                .unwrap()
                .clone();
            bind_actual(&runtime, "native-processing", next_operation, &entry)
        });
        runtime.retire_completed_window().unwrap();
        assert!(runtime.dag.get(&key).is_none());
        assert!(!runtime.analysis_results.contains_key(&key));
        assert!(
            runtime.capabilities.get(&namespace_id).unwrap().is_none(),
            "the original full-namespace capability must retire normally"
        );
        assert!(runtime
            .capabilities
            .get(&seeds[1].capability.id)
            .unwrap()
            .is_some());
        if let Some(next) = next {
            runtime.insert(vec![next.clone()]).unwrap();
            definition = next;
        }
        while runtime.frontier.pop().is_some() {}
    }
    assert!(runtime
        .dag
        .definitions()
        .all(|(_, definition)| definition.work.adapter_id != "native-processing"));
    assert!(runtime.capabilities.get(&namespace_id).unwrap().is_none());
    assert!(runtime.dag.get(&metadata_key).is_some());
    runtime.prepare_activity(&metadata_key).unwrap();
    publish_actual_metadata_output(&mut runtime, &metadata_key, &metadata);
    assert_eq!(runtime.states[&metadata_key], ActivityState::Succeeded);
    let receipt = runtime.analysis_results[&metadata_key].receipt.id.clone();
    assert_eq!(
        runtime.analysis_results[&metadata_key].profile_id,
        "kubernetes-metadata"
    );
    runtime.retire_completed_window().unwrap();
    assert!(runtime.dag.get(&metadata_key).is_none());
    assert!(!runtime.analysis_results.contains_key(&metadata_key));
    assert_archived_support(
        &runtime,
        &consumer,
        StructureGoal::Analyze,
        &metadata_key,
        &receipt,
    );
}

fn assert_qualified_metadata_negatives(
    runtime: &Coordinator<'_>,
    definition: &crate::structure_runtime::ActivityDefinition,
    target: &domain::structure::TargetSelector,
    seeds: &[crate::structure_runtime::frontier::CapabilityEntry],
) {
    let mut unrelated_fixture = Fixture::new();
    let unrelated = unrelated_fixture.observed_directory("unrelated-metadata-retirement");
    let (unrelated_namespace, unrelated_target, _) =
        unrelated_fixture.namespace_targets(&unrelated);
    let mut capabilities = CapabilityIndex::with_limits(32, 256).unwrap();
    let mut frontier = Frontier::new(32).unwrap();
    let mut entries = seeds.to_vec();
    entries.push(unrelated_namespace);
    capabilities
        .prepare_batch(&entries, &mut frontier)
        .unwrap()
        .publish();
    let mut captures = runtime.authorized_captures.clone();
    captures.insert(
        canonical_identity("source-capture-v1", &unrelated.capture).unwrap(),
        unrelated.capture,
    );
    assert!(
        !crate::structure_runtime::goal_requirements::analysis_for_target(
            runtime.start.request,
            definition,
            &unrelated_target,
            &capabilities,
            &captures
        )
        .unwrap()
    );
    let mut filtered = target.clone();
    let domain::structure::TargetSelector::Namespace { query, .. } = &mut filtered else {
        panic!("namespace target");
    };
    query
        .filters
        .insert(domain::structure::NamespaceFilter::EntryKind {
            native_kind: "file".into(),
        });
    assert!(
        !crate::structure_runtime::goal_requirements::analysis_for_target(
            runtime.start.request,
            definition,
            &filtered,
            &capabilities,
            &captures
        )
        .unwrap()
    );
}

fn bind_actual(
    runtime: &Coordinator<'_>,
    adapter: &str,
    operation: &str,
    entry: &crate::structure_runtime::frontier::CapabilityEntry,
) -> crate::structure_runtime::ActivityDefinition {
    let decision = runtime
        .start
        .registry
        .get(adapter, operation)
        .unwrap()
        .bind(&BindingContext {
            request: runtime.start.request,
            changed: entry,
            capabilities: &runtime.capabilities,
            admitted_captures: &runtime.authorized_captures,
            source_queries: None,
        })
        .unwrap();
    let BindingDecision::Bound(mut definitions) = decision else {
        panic!("actual {adapter}/{operation} must bind");
    };
    assert_eq!(definitions.len(), 1);
    definitions.pop().unwrap()
}

fn assert_archived_support(
    runtime: &Coordinator<'_>,
    consumer: &str,
    goal: StructureGoal,
    key: &str,
    receipt: &str,
) {
    let repository = StructureRunRepo::new(&*runtime.start.connection);
    let owner = runtime.start.owner;
    let stored = repository
        .get_activity(&owner.key, &owner.attempt_id, key)
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.registration.activity.output_receipt.as_deref(),
        Some(receipt)
    );
    let mut cursor = None;
    let mut archived = Vec::new();
    loop {
        let page = repository
            .list_window_outputs(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    limit: 1,
                    max_bytes: 1024 * 1024,
                    cursor,
                },
            )
            .unwrap();
        for output in page.entries {
            archived.extend(
                serde_json::from_value::<Vec<domain::structure::StructureGoalResult>>(
                    output["goals"].clone(),
                )
                .unwrap(),
            );
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let result = archived.iter().find(|result| result.consumer_id == consumer
        && result.goal == goal && result.work_keys.iter().any(|work| work == key))
        .unwrap_or_else(|| panic!("retiring actual producer lost qualified {goal:?} consumer {consumer}; key={key}; archived={archived:?}"));
    assert!(result
        .evidence_ids
        .iter()
        .any(|evidence| evidence == receipt));
    assert_eq!(result.status, domain::structure::TargetStatus::Verified);
}

fn publish_actual_metadata_output(
    runtime: &mut Coordinator<'_>,
    key: &str,
    definition: &crate::structure_runtime::ActivityDefinition,
) {
    let permit = runtime
        .resources
        .try_activity(runtime.start.cancel)
        .unwrap();
    let consumers = runtime.target_control.consumers(key).unwrap();
    let input_proofs = definition
        .work
        .input_capability_versions
        .iter()
        .filter_map(|id| {
            runtime
                .proofs
                .get(id)
                .map(|proof| (id.clone(), proof.clone()))
        })
        .collect();
    let output = {
        let _scope = permit.pool().enter();
        runtime
            .start
            .registry
            .get(&definition.work.adapter_id, &definition.work.operation_id)
            .unwrap()
            .execute(
                definition,
                &ExecutionContext {
                    connection: runtime.start.connection.read(),
                    case_root: runtime.start.case_root,
                    request: runtime.start.request,
                    owner: runtime.start.owner,
                    batch: &runtime.batch,
                    input_proofs: &input_proofs,
                    cancel: runtime.start.cancel,
                    resources: &runtime.resources,
                    consumers: &consumers,
                },
            )
            .unwrap()
    };
    let prepared = {
        let _scope = permit.pool().enter();
        crate::structure_runtime::workers::PreparedCompletion {
            checkpoint: crate::structure_runtime::stored_output::prepare(
                &runtime.start.connection.read(),
                runtime.start.case_root,
                &output,
            )
            .unwrap(),
            lineage: crate::structure_runtime::lineage_completion::prepare_output(
                &runtime.start.connection.read(),
                runtime.start.case_root,
                runtime.start.owner,
                definition,
                &output,
                &runtime.start.request.resource_policy,
                runtime.start.cancel,
            )
            .unwrap(),
        }
    };
    assert!(prepared.lineage.as_ref().unwrap().manifest().page_count > 0);
    let mut pending = Some(
        runtime
            .complete(key, definition, output, permit, prepared)
            .unwrap(),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while pending.is_some() && std::time::Instant::now() < deadline {
        let _investigation = runtime
            .advance_publication(&mut pending, false, false)
            .unwrap();
        if pending.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    assert!(pending.is_none());
}
