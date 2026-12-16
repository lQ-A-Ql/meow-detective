use crate::tests::{
    analysis_page_visitor, analysis_results, fixture, layers, namespace_processing,
};
#[path = "structure_runtime_blocked_source.rs"]
mod blocked_source;
#[path = "structure_runtime_goal_retirement.rs"]
mod goal_retirement;
#[path = "structure_runtime_metadata_retirement.rs"]
mod metadata_retirement;
#[path = "structure_runtime_namespace_retirement.rs"]
mod namespace_retirement;
use crate::tests::runs;

use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    canonical_identity, ActivityState, CapabilityKind, StructureAttemptRef, StructureGoal,
    StructureSubmission, TargetFailure, TargetStatus,
};
use source_kernel::source_runtime::verification::VerificationBatch;

use super::{Coordinator, RuntimeStart};
use crate::structure_runtime::{
    analysis_source_seeds,
    frontier::{CapabilityEntry, CapabilityIndex, Frontier, PendingBindings},
    register_layer_analysis,
    run_resources::RunResources,
    source_scope_id, ActivityDag, ExecutableRegistry, LayerAnalysisProfile,
};

#[test]
fn late_real_kv_reference_clears_the_coordinator_candidate_and_executes_one_native_analysis() {
    let mut fixture = fixture::Fixture::new();
    let excluded = fixture.source("excluded", b"unselected RAW source");
    let member =
        layers::logical_source(&fixture, "member", &[("capture.txt", b"member reference")]);
    let unrelated =
        layers::logical_source(&fixture, "unrelated", &[("capture.txt", b"other member")]);
    let control = layers::logical_source(&fixture, "control", &[(
        "etc/kubernetes/manifests/kube-apiserver.yaml",
        b"apiVersion: v1\nkind: Pod\nmetadata:\n  name: kube-apiserver\nspec:\n  containers:\n    - name: kube-apiserver\n      image: registry.k8s.io/kube-apiserver:v1.31.0\n",
    )]);
    let mut request = fixture.request(vec![member.clone(), unrelated.clone(), control.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request
        .analysis_profiles
        .extend(["ceph-osd-metadata".into(), "kubernetes-metadata".into()]);
    let scope = source_scope_id(&request).unwrap();
    let references = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &member,
        &scope,
        LayerAnalysisProfile::CephOsdMetadata,
        "osd-metadata",
    )
    .unwrap();
    let member_ref = references
        .iter()
        .find(|entry| entry.capability.kind == CapabilityKind::MemberMetadata)
        .unwrap();
    let kv = references
        .iter()
        .find(|entry| entry.capability.kind == CapabilityKind::KvInventory)
        .unwrap();
    let other_kv = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &unrelated,
        &scope,
        LayerAnalysisProfile::CephOsdMetadata,
        "osd-metadata",
    )
    .unwrap()
    .into_iter()
    .find(|entry| entry.capability.kind == CapabilityKind::KvInventory)
    .unwrap();
    let control = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &control,
        &scope,
        LayerAnalysisProfile::KubernetesMetadata,
        "control-plane",
    )
    .unwrap();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_layer_analysis(&mut registry).unwrap();
    let owner = runs::running(&fixture.connection, &request, "late-kv", "attempt", "owner");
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
    let projection =
        persistence_sqlite::repositories::evidence_lineage_repo::ProjectionSession::new(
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
    publish(&mut runtime, std::slice::from_ref(member_ref));
    runtime.drive().unwrap();
    assert_eq!(runtime.pending.len(), 1);
    assert!(runtime.states.is_empty());
    let candidate = runtime.waiting.keys().next().unwrap().clone();
    let target_id = runtime.waiting[&candidate].3.clone();
    assert_eq!(
        runtime.results[&target_id].status,
        TargetStatus::NeedsEvidence
    );
    publish(&mut runtime, &[other_kv]);
    publish(&mut runtime, &control);
    runtime.drive().unwrap();
    assert_eq!(runtime.pending.len(), 1);
    assert!(runtime.waiting.contains_key(&candidate));
    assert_eq!(runtime.analysis_results.len(), 1);
    assert!(runtime
        .analysis_results
        .values()
        .all(|result| result.profile_id == "kubernetes-metadata"));
    publish(&mut runtime, std::slice::from_ref(kv));
    runtime.discover(&kv.capability.id).unwrap();
    assert!(runtime.pending.is_empty());
    assert!(runtime.waiting.is_empty());
    let definitions = runtime
        .dag
        .definitions()
        .filter(|(_, definition)| definition.work.adapter_id == "ceph-osd-metadata")
        .collect::<Vec<_>>();
    assert_eq!(definitions.len(), 1);
    let key = definitions[0].0.clone();
    assert_eq!(
        definitions[0].1.work.input_capability_versions,
        references
            .iter()
            .map(|entry| entry.capability.id.clone())
            .collect()
    );
    assert_eq!(definitions[0].1.subject.identity().unwrap(), target_id);
    publish(&mut runtime, std::slice::from_ref(kv));
    runtime.discover(&member_ref.capability.id).unwrap();
    runtime.drive().unwrap();
    let report = runtime.report().unwrap();
    assert_eq!(report.pending_bindings, 0);
    assert_eq!(report.activities.len(), 2);
    let native = report
        .activities
        .iter()
        .find(|activity| activity.work_key == key)
        .unwrap();
    assert_eq!(native.state, ActivityState::Blocked);
    assert_eq!(
        native.failure,
        Some(TargetFailure::MissingCapabilities {
            capabilities: [CapabilityKind::MemberMetadata].into_iter().collect(),
        })
    );
    assert!(native.output_receipt.is_none());
    assert_eq!(report.analysis_results.len(), 1);
    let independent = report.analysis_results.values().next().unwrap();
    assert_ne!(independent.source_revision, excluded.source);
    assert!(!request.source_scope.contains(&excluded));
    independent.receipt.validate().unwrap();
    assert!(serde_json::to_string(&independent.details)
        .unwrap()
        .contains("kube-apiserver"));
    assert_eq!(
        report
            .target_results
            .iter()
            .filter(|target| target.status == TargetStatus::Verified)
            .count(),
        1
    );
}

fn publish(runtime: &mut Coordinator<'_>, entries: &[CapabilityEntry]) {
    runtime
        .capabilities
        .prepare_batch(entries, &mut runtime.frontier)
        .unwrap()
        .publish();
}

#[test]
fn production_namespace_input_activity_publishes_late_file_evidence_and_completes_linux_analysis() {
    use crate::structure_runtime::{ActivityProof, BindingContext, BindingDecision};
    let mut fixture = fixture::Fixture::new();
    let excluded = fixture.source("excluded-production", b"outside requested source");
    let guest = layers::logical_source_with_platform(
        &fixture,
        "linux-guest",
        &[
            ("etc/os-release", b"ID=debian\nVERSION_ID=\"12\"\n"),
            (
                "etc/passwd",
                b"root:x:0:0:root:/root:/bin/bash\nalice:x:1000:1000:Alice:/home/alice:/bin/bash\n",
            ),
        ],
        Some("linux"),
    );
    let control = layers::logical_source(&fixture, "independent-control", &[(
        "etc/kubernetes/manifests/kube-apiserver.yaml",
        b"apiVersion: v1\nkind: Pod\nmetadata:\n  name: kube-apiserver\nspec:\n  containers:\n    - name: kube-apiserver\n      image: registry.k8s.io/kube-apiserver:v1.31.0\n",
    )]);
    let mut request = fixture.request(vec![guest.clone(), control.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request
        .analysis_profiles
        .extend(["guest-linux-artifacts".into(), "kubernetes-metadata".into()]);
    request.resource_policy.page_rows = 1;
    request.resource_policy.active_work_items = 4;
    let scope = source_scope_id(&request).unwrap();
    let references = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &guest,
        &scope,
        LayerAnalysisProfile::GuestLinuxArtifacts,
        &guest.source.source_id,
    )
    .unwrap();
    let namespace = references
        .iter()
        .find(|entry| entry.capability.kind == CapabilityKind::Namespace)
        .unwrap()
        .clone();
    let control = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &control,
        &scope,
        LayerAnalysisProfile::KubernetesMetadata,
        &control.source.source_id,
    )
    .unwrap();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    crate::structure_runtime::goal_requirements::register_requested_analysis(
        &mut registry,
        &request.goals,
        &request.analysis_profiles,
        vec![],
        crate::structure_runtime::native_processing::NativeProcessingSettings {
            analysis_mode: import_core::import_analysis::ImportAnalysisMode::default(),
            max_workers: None,
            projection_policy: Default::default(),
        },
        Default::default(),
        None,
    )
    .unwrap();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "late-production-files",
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
    let projection =
        persistence_sqlite::repositories::evidence_lineage_repo::ProjectionSession::new(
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
    publish(&mut runtime, std::slice::from_ref(&namespace));
    let analysis = registry
        .get("guest-linux-artifacts", "analyze-published-native-state")
        .unwrap();
    let BindingDecision::RequiresEvidence {
        candidate_id,
        prerequisites,
        result,
    } = analysis
        .bind(&BindingContext {
            request: &request,
            changed: &namespace,
            capabilities: &runtime.capabilities,
            admitted_captures: &runtime.authorized_captures,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("the real namespace reference must await FileRange evidence");
    };
    assert_eq!(prerequisites.len(), 1);
    assert_eq!(
        prerequisites.iter().next().unwrap().kind,
        CapabilityKind::FileRange
    );
    let target_id = result.target_id.clone();
    runtime.discover(&namespace.capability.id).unwrap();
    assert!(runtime.pending.get(&candidate_id).unwrap().is_some());
    publish(&mut runtime, &control);
    let proof = namespace_processing::validate_namespace_for_processing(
        fixture.root.path(),
        &guest.source,
        &cancel,
    )
    .unwrap();
    let mut catalog = namespace.clone();
    catalog.capability = domain::structure::CapabilityRef::new(
        namespace.capability.target_id.clone(),
        namespace.capability.view_id.clone(),
        CapabilityKind::Namespace,
        guest.source.revision,
        domain::structure::CapabilityIntegrity::NativeVerified {
            verifier_id: proof.receipt().verifier_id.clone(),
            witness_sha256: proof.receipt().output_sha256.clone(),
        },
        namespace.capability.coverage.clone(),
    )
    .unwrap();
    catalog.native_roles = [
        crate::structure_runtime::native_catalog::NATIVE_CATALOG_NAMESPACE_ROLE.into(),
        canonical_identity("registered-derived-capture-v1", &guest).unwrap(),
    ]
    .into_iter()
    .collect();
    runtime.proofs.insert(
        catalog.capability.id.clone(),
        Arc::new(ActivityProof::Snapshot(Box::new(proof))),
    );
    publish(&mut runtime, &[catalog]);
    runtime.drive().unwrap();
    assert!(runtime.pending.is_empty());
    assert!(!runtime.waiting.contains_key(&candidate_id));
    let report = runtime.report().unwrap();
    assert_eq!(report.pending_bindings, 0);
    drop(_resource_scope);
    let linux = analysis_results::read(
        &fixture.connection,
        fixture.root.path(),
        &owner,
        "guest-linux-artifacts",
    );
    assert_eq!(linux.len(), 2);
    assert_eq!(
        linux
            .iter()
            .filter(|result| result.receipt.target_id == target_id)
            .count(),
        1
    );
    let mut details = String::new();
    for result in &linux {
        assert_eq!(result.receipt.input_capability_ids.len(), 2);
        assert_eq!(result.receipt.source_revision, guest.source);
        assert_ne!(result.receipt.source_revision, excluded.source);
        let manifest = serde_json::from_value(result.output["candidatePages"].clone()).unwrap();
        analysis_page_visitor::visit_analysis_pages(
            fixture.root.path(),
            &guest.source,
            &manifest,
            &cancel,
            |value| {
                details.push_str(&serde_json::to_string(&value).unwrap());
                Ok(())
            },
        )
        .unwrap();
    }
    assert!(details.contains("debian") && details.contains("alice"));
    assert!(report
        .target_results
        .iter()
        .all(|target| target.status == TargetStatus::Verified));
    let inputs = analysis_results::read(
        &fixture.connection,
        fixture.root.path(),
        &owner,
        "layer-analysis-inputs",
    );
    let mut files = std::collections::BTreeSet::new();
    for input in inputs {
        if input.output["guestPage"].is_null() {
            continue;
        }
        let capabilities: Vec<CapabilityEntry> =
            serde_json::from_value(input.output["entries"].clone()).unwrap();
        for entry in capabilities {
            if entry.capability.kind == CapabilityKind::FileRange {
                assert!(linux.iter().any(|result| {
                    result
                        .receipt
                        .input_capability_ids
                        .contains(&entry.capability.id)
                }));
                files.insert(entry.capability.id);
            }
        }
    }
    assert_eq!(files.len(), 2);
}
