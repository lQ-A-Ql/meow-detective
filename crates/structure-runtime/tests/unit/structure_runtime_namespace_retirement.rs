use super::publish;
use crate::{
    structure_runtime::{
        coordinator::Coordinator,
        frontier::{CapabilityIndex, Frontier, PendingBindings},
        goal_requirements::register_requested_analysis,
        native_processing::NativeProcessingSettings,
        run_resources::RunResources,
        source_scope_id, ActivityDag, BindingContext, BindingDecision, ExecutableRegistry,
        ExecutionContext, RuntimeStart,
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
fn retiring_platform_keeps_resident_namespace_result_and_source_inventory() {
    for candidate in 0..32 {
        let mut fixture = Fixture::new();
        let input = fixture.observed_directory_with_files(
            &format!("namespace-owner-{candidate}"),
            &[("home/analyst/.bash_history", b"whoami\n")],
        );
        let _ = fixture.namespace_targets(&input);
        let mut request = fixture.request(vec![input.capture.clone()]);
        request.goals.insert(StructureGoal::Analyze);
        request.analysis_profiles.insert("native-import".into());
        request.resource_policy.active_work_items = 2;
        request.resource_policy.page_rows = 1;
        let consumer = canonical_identity("source-capture-v1", &input.capture).unwrap();
        let scope = source_scope_id(&request).unwrap();
        let mut registry = ExecutableRegistry::new(32).unwrap();
        crate::structure_runtime::native_catalog::register_published_catalog(&mut registry)
            .unwrap();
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
        let source_seed = crate::structure_runtime::native_catalog::published_source_seed(
            &fixture.connection,
            &input.capture,
            &scope,
        )
        .unwrap();
        let owner = fixture.running(&request, "namespace-owner-retirement");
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
        publish(&mut runtime, std::slice::from_ref(&source_seed));
        let catalog = bind_actual(
            &runtime,
            "native-catalog",
            "query-published-namespace-catalog",
            &source_seed,
        );
        let catalog_key = catalog.key().unwrap();
        runtime.insert(vec![catalog.clone()]).unwrap();
        while runtime.frontier.pop().is_some() {}
        runtime.prepare_activity(&catalog_key).unwrap();
        publish_actual_output(&mut runtime, &catalog_key, &catalog);
        let namespace_seed = runtime
            .capabilities
            .entries()
            .find(|entry| entry.native_roles.contains("native-catalog-namespace"))
            .unwrap()
            .clone();
        assert!(runtime.proofs.contains_key(&namespace_seed.capability.id));
        let namespace = bind_actual(
            &runtime,
            "native-namespace",
            "traverse-native-namespace",
            &namespace_seed,
        );
        let platform = bind_actual(
            &runtime,
            "native-processing",
            "process-platform",
            &namespace_seed,
        );
        let namespace_key = namespace.key().unwrap();
        let platform_key = platform.key().unwrap();
        // Retirement follows actual work-key ordering. Choose a bounded genuine
        // fixture that naturally retires Platform before the namespace owner.
        if platform_key >= namespace_key {
            continue;
        }
        runtime.retire_completed_window().unwrap();
        assert!(runtime.dag.get(&catalog_key).is_none());
        runtime
            .insert(vec![namespace.clone(), platform.clone()])
            .unwrap();
        while runtime.frontier.pop().is_some() {}
        runtime.prepare_activity(&namespace_key).unwrap();
        publish_actual_output(&mut runtime, &namespace_key, &namespace);
        let target_id = namespace.subject.identity().unwrap();
        let expected = runtime.results[&target_id].clone();
        let receipt = runtime.proofs[&namespace_key].id().to_owned();
        runtime.prepare_activity(&platform_key).unwrap();
        publish_actual_output(&mut runtime, &platform_key, &platform);
        assert_eq!(runtime.states[&namespace_key], ActivityState::Succeeded);
        assert_eq!(runtime.states[&platform_key], ActivityState::Succeeded);
        assert!(runtime.target_control.plan.work_consumers[&platform_key].contains(&target_id));
        runtime.retire_completed_window().unwrap();
        assert!(runtime.dag.get(&platform_key).is_none());
        assert!(runtime.dag.get(&namespace_key).is_some());
        assert_eq!(
            runtime.results.get(&target_id),
            Some(&expected),
            "retiring an analysis consumer must preserve the resident namespace owner's result"
        );
        runtime.retire_completed_window().unwrap();
        assert!(runtime.dag.get(&namespace_key).is_none());
        assert!(!runtime.results.contains_key(&target_id));
        assert_archived_support(
            &runtime,
            &consumer,
            StructureGoal::Inventory,
            &namespace_key,
            &receipt,
        );
        return;
    }
    panic!("no actual Platform-first fixture found in 32 bounded candidates");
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

fn publish_actual_output(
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
