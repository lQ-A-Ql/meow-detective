#[path = "support/analysis_page_visitor.rs"]
mod analysis_page_visitor;
#[path = "support/analysis_page_results.rs"]
mod analysis_pages;
use structure_runtime::structure_runtime as runtime;
#[path = "support/capability_index_test_ext.rs"]
mod capability_index_test_ext;
#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_layer_fixture.rs"]
mod layers;
#[path = "support/structure_runtime_run.rs"]
mod runs;

use std::sync::{atomic::AtomicBool, Arc};

use capability_index_test_ext::CapabilityIndexTestExt;
use domain::structure::{ActivityState, StructureGoal, TargetStatus};
use persistence_sqlite::repositories::{
    structure_activity_repo::ActivityRecord,
    structure_run_repo::{RunActivityRegistration, RunActivityUpdate, StructureRunRepo},
};
use structure_runtime::structure_runtime::{
    analysis_source_seeds,
    frontier::{self, CapabilityIndex},
    register_layer_analysis, run,
    run_resources::RunResources,
    source_scope_id,
    target_control::ActivityConsumers,
    BindingContext, BindingDecision, ExecutableRegistry, LayerAnalysisProfile, RuntimeStart,
};

use fixture::Fixture;

const MANIFEST: &[u8] = b"apiVersion: v1\nkind: Pod\nmetadata:\n  name: kube-apiserver\n  namespace: kube-system\nspec:\n  hostNetwork: true\n  containers:\n    - name: kube-apiserver\n      image: registry.k8s.io/kube-apiserver:v1.31.0\n      command:\n        - kube-apiserver\n        - --etcd-servers=https://127.0.0.1:2379\n";

#[test]
fn control_plane_metadata_analysis_completes_without_a_guest_platform_or_disk_backend() {
    let fixture = Fixture::new();
    let unrelated = fixture.source(
        "unrelated",
        b"another acquired source outside the selected scope",
    );
    let capture = layers::logical_source(
        &fixture,
        "control",
        &[("etc/kubernetes/manifests/kube-apiserver.yaml", MANIFEST)],
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request
        .analysis_profiles
        .insert("kubernetes-metadata".into());
    let scope = source_scope_id(&request).unwrap();
    let seeds = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &capture,
        &scope,
        LayerAnalysisProfile::KubernetesMetadata,
        "control-plane",
    )
    .unwrap();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_layer_analysis(&mut registry).unwrap();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "metadata-run",
        "metadata-attempt",
        "metadata-owner",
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
    assert_eq!(report.activities.len(), 1);
    assert_eq!(report.activities[0].state, ActivityState::Succeeded);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    assert_eq!(report.analysis_results.len(), 1);
    let result = report.analysis_results.values().next().unwrap();
    assert_eq!(result.profile_id, "kubernetes-metadata");
    assert_eq!(result.source_revision, capture.source);
    assert_ne!(result.source_revision, unrelated.source);
    result.receipt.validate().unwrap();
    let encoded = serde_json::to_string(&result.details).unwrap();
    assert!(encoded.contains("kube-apiserver"));
    assert!(!encoded.contains(fixture.root.path().to_str().unwrap()));
    assert_eq!(
        infrastructure::hashing::sha256_bytes(&serde_json::to_vec(&result.details).unwrap()),
        result.receipt.output_sha256
    );
    let stored = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &capture.source,
        &result.storage.receipt_id,
    )
    .unwrap();
    assert_eq!(stored.output, result.details);
    assert_eq!(stored.receipt, result.receipt);
}

#[test]
fn running_analysis_activity_resumes_with_its_original_owner_and_attempt() {
    let fixture = Fixture::new();
    let capture = layers::logical_source(
        &fixture,
        "resumable",
        &[("etc/kubernetes/manifests/kube-apiserver.yaml", MANIFEST)],
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request
        .analysis_profiles
        .insert("kubernetes-metadata".into());
    let scope = source_scope_id(&request).unwrap();
    let seeds = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &capture,
        &scope,
        LayerAnalysisProfile::KubernetesMetadata,
        "control-plane",
    )
    .unwrap();
    assert_eq!(seeds.len(), 1);
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_layer_analysis(&mut registry).unwrap();
    let mut index = CapabilityIndex::new(8).unwrap();
    index.publish(seeds[0].clone()).unwrap();
    let BindingDecision::Bound(mut definitions) = registry
        .get("kubernetes-metadata", "analyze-published-native-state")
        .unwrap()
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
            changed: &seeds[0],
            capabilities: &index,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("published metadata capability must bind analysis");
    };
    assert_eq!(definitions.len(), 1);
    let definition = definitions.pop().unwrap();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "resumable-run",
        "resumable-attempt",
        "resumable-owner",
    );
    let mut record = ActivityRecord {
        case_id: request.case_id.clone(),
        run_id: owner.activity_run_id().unwrap(),
        work_key: definition.key().unwrap(),
        attempt_id: owner.attempt_id.clone(),
        owner_id: owner.owner_id.clone(),
        definition_sha256: definition.definition_digest().unwrap(),
        input_capability_ids: definition.work.input_capability_versions.clone(),
        target_id: definition.subject.identity().unwrap(),
        state: ActivityState::Pending,
        output_receipt: None,
        failure: None,
    };
    let repo = StructureRunRepo::new(&fixture.connection);
    repo.register_activities(
        &owner,
        &[RunActivityRegistration {
            activity: record.clone(),
            definition: serde_json::to_value(&definition).unwrap(),
            dependencies: definition.dependencies.clone(),
        }],
    )
    .unwrap();
    for state in [
        ActivityState::Ready,
        ActivityState::Admitted,
        ActivityState::Running,
    ] {
        repo.transition_activity(
            &owner,
            RunActivityUpdate {
                work_key: &record.work_key,
                expected: record.state,
                next: state,
                receipt: None,
                failure: None,
            },
        )
        .unwrap();
        record.state = state;
    }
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
    assert_eq!(report.activities.len(), 1);
    assert_eq!(report.activities[0].state, ActivityState::Succeeded);
    assert_eq!(report.activities[0].attempt_id, record.attempt_id);
    assert_eq!(report.activities[0].owner_id, record.owner_id);
    assert_eq!(report.analysis_results.len(), 1);
}

#[test]
fn snapshot_analysis_proof_rejects_generation_invalidation_and_releases_ownership() {
    use domain::structure::StructureAttemptRef;
    use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisSession;
    use std::collections::BTreeSet;
    let fixture = Fixture::new();
    let capture = layers::logical_source(&fixture, "source", &[("etc/os-release", b"ID=debian\n")]);
    let session = SnapshotAnalysisSession::acquire(
        fixture.root.path(),
        &capture.source,
        "metadata-target".into(),
        BTreeSet::from(["input-capability".into()]),
        StructureAttemptRef {
            attempt_id: "attempt".into(),
            owner: "owner".into(),
        },
        "native-state-analysis".into(),
        "1".into(),
    )
    .unwrap();
    let proof = session.seal(&serde_json::json!({"id": "debian"})).unwrap();
    let report = proof.receipt().clone();
    proof.validate().unwrap();
    source_kernel::source_runtime::invalidate_source(
        &capture.source.case_id,
        &capture.source.source_id,
    );
    assert!(proof.validate().is_err());
    drop(proof);
    report.validate().unwrap();
}

#[test]
fn exact_analysis_view_filters_other_sources_and_keeps_one_summary_proof() {
    use domain::structure::VersionSelection;
    let fixture = Fixture::new();
    let first = layers::logical_source(
        &fixture,
        "first",
        &[("etc/kubernetes/manifests/kube-apiserver.yaml", MANIFEST)],
    );
    let second = layers::logical_source(
        &fixture,
        "second",
        &[("etc/kubernetes/manifests/kube-apiserver.yaml", MANIFEST)],
    );
    let mut request = fixture.request(vec![first.clone(), second.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request
        .analysis_profiles
        .insert("kubernetes-metadata".into());
    let scope = source_scope_id(&request).unwrap();
    let seed = |capture: &domain::structure::SourceCaptureRef| {
        analysis_source_seeds(
            &fixture.connection,
            fixture.root.path(),
            capture,
            &scope,
            LayerAnalysisProfile::KubernetesMetadata,
            "control-plane",
        )
        .unwrap()
    };
    let first_seed = seed(&first);
    let second_seed = seed(&second);
    request.version_selection = VersionSelection::Exact {
        view_id: first_seed[0].capability.view_id.clone(),
    };
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_layer_analysis(&mut registry).unwrap();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "exact-run",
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
        second_seed.into_iter().chain(first_seed).collect(),
        vec![],
    )
    .unwrap();
    assert_eq!(report.activities.len(), 1);
    assert_eq!(
        report
            .analysis_results
            .values()
            .next()
            .unwrap()
            .source_revision,
        first.source
    );
}

#[test]
fn namespace_summary_rejects_changed_counts_and_unbound_page_proofs() {
    use source_kernel::source_runtime::verification::VerificationBatch;
    use std::collections::BTreeMap;
    use structure_runtime::structure_runtime::{
        frontier::CapabilityIndex, BindingContext, BindingDecision, ExecutionContext, RuntimeError,
    };
    let fixture = Fixture::new();
    let capture = layers::logical_source(
        &fixture,
        "summary",
        &[("etc/kubernetes/manifests/kube-apiserver.yaml", MANIFEST)],
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request
        .analysis_profiles
        .insert("kubernetes-metadata".into());
    let seed = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &capture,
        &source_scope_id(&request).unwrap(),
        LayerAnalysisProfile::KubernetesMetadata,
        "control-plane",
    )
    .unwrap()
    .remove(0);
    let mut index = CapabilityIndex::new(8).unwrap();
    index.publish(seed.clone()).unwrap();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_layer_analysis(&mut registry).unwrap();
    let operation = registry
        .get("kubernetes-metadata", "analyze-published-native-state")
        .unwrap();
    let BindingDecision::Bound(activities) = operation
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
            changed: &seed,
            capabilities: &index,
            source_queries: None,
        })
        .unwrap()
    else {
        unreachable!()
    };
    let batch = VerificationBatch::new(None).unwrap();
    let resources = RunResources::new(&request.resource_policy).unwrap();
    let _resource_scope = resources.enter();
    let consumers = ActivityConsumers::direct(&activities[0]).unwrap();
    let output = operation
        .execute(
            &activities[0],
            &ExecutionContext {
                connection: &fixture.connection,
                case_root: fixture.root.path(),
                request: &request,
                owner: &domain::structure::RunOwner {
                    key: domain::structure::RunKey {
                        case_id: request.case_id.clone(),
                        run_id: "layer-analysis".into(),
                    },
                    attempt_id: "attempt".into(),
                    owner_id: "owner".into(),
                },
                batch: &batch,
                input_proofs: &BTreeMap::new(),
                cancel: &Arc::new(AtomicBool::new(false)),
                resources: &resources,
                consumers: &consumers,
            },
        )
        .unwrap();
    output.validate(&activities[0]).unwrap();
    let mut output = output;
    let domain::structure::TargetCoverage::Namespace(coverage) =
        &mut output.target_results[0].coverage
    else {
        unreachable!()
    };
    coverage.pages[0].object_count = 100;
    assert!(matches!(
        output.validate(&activities[0]),
        Err(RuntimeError::InvalidOutput)
    ));
}

#[test]
fn guest_linux_uses_shared_artifact_parser_and_unknown_guest_does_not_block_metadata() {
    let fixture = Fixture::new();
    let capture = layers::logical_source_with_platform(
        &fixture,
        "linux-guest",
        &[
            (
                "etc/os-release",
                b"NAME=\"Debian GNU/Linux\"\nID=debian\nVERSION_ID=\"12\"\n",
            ),
            (
                "etc/passwd",
                b"root:x:0:0:root:/root:/bin/bash\nalice:x:1000:1000:Alice:/home/alice:/bin/bash\n",
            ),
        ],
        Some("linux"),
    );
    let control = layers::logical_source(
        &fixture,
        "control-node",
        &[("etc/kubernetes/manifests/kube-apiserver.yaml", MANIFEST)],
    );
    let mut request = fixture.request(vec![capture.clone(), control.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request.resource_policy.page_rows = 1;
    request.resource_policy.active_work_items = 4;
    request
        .analysis_profiles
        .extend(["guest-linux-artifacts".into(), "kubernetes-metadata".into()]);
    let scope = source_scope_id(&request).unwrap();
    let mut seeds = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &capture,
        &scope,
        LayerAnalysisProfile::GuestLinuxArtifacts,
        "guest-files",
    )
    .unwrap();
    seeds.extend(
        analysis_source_seeds(
            &fixture.connection,
            fixture.root.path(),
            &control,
            &scope,
            LayerAnalysisProfile::KubernetesMetadata,
            "control-plane",
        )
        .unwrap(),
    );
    let mut registry = ExecutableRegistry::new(16).unwrap();
    structure_runtime::structure_runtime::goal_requirements::register_requested_analysis(
        &mut registry,
        &request.goals,
        &request.analysis_profiles,
        vec![],
        structure_runtime::structure_runtime::native_processing::NativeProcessingSettings {
            analysis_mode: Default::default(),
            max_workers: None,
            projection_policy: Default::default(),
        },
        None,
    )
    .unwrap();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "layer-combination",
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
    assert_eq!(report.activity_count, 5);
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    let guests = analysis_pages::read(
        &fixture.connection,
        fixture.root.path(),
        &owner,
        "guest-linux-artifacts",
    );
    assert_eq!(guests.len(), 2);
    let mut encoded = String::new();
    for guest in guests {
        let manifest = serde_json::from_value(guest.output["candidatePages"].clone()).unwrap();
        analysis_page_visitor::visit_analysis_pages(
            fixture.root.path(),
            &guest.receipt.source_revision,
            &manifest,
            &Arc::new(AtomicBool::new(false)),
            |value| {
                encoded.push_str(&serde_json::to_string(&value).unwrap());
                Ok(())
            },
        )
        .unwrap();
    }
    assert!(encoded.contains("debian"));
    assert!(encoded.contains("alice"));
    let control = analysis_pages::read(
        &fixture.connection,
        fixture.root.path(),
        &owner,
        "kubernetes-metadata",
    );
    assert_eq!(control.len(), 1);
    assert!(control[0].output["controlPlaneObserved"].as_bool().unwrap());
    assert_current_layer_facts_available(&fixture);
}

fn assert_current_layer_facts_available(fixture: &Fixture) {
    use domain::evidence_lineage::{AssertionSemanticVersion, EvidenceAvailability, EvidenceRef};
    use transport::dto::evidence_lineage::{
        EvidenceLineageDirectionDto, EvidenceLineageEntryDto, EvidenceLineageRequestDto,
    };
    let active = source_kernel::active_case::ActiveCase::new(
        persistence_sqlite::repositories::case_repo::CaseRepo::new(&fixture.connection)
            .find_by_id(&fixture.case_id)
            .unwrap()
            .unwrap(),
        fixture.root.path().to_owned(),
        persistence_sqlite::open_existing_case_read_only(&fixture.root.path().join("app.db"))
            .unwrap(),
    );
    let service = structure_runtime::evidence_lineage_service::EvidenceLineageService::new();
    let facts: Vec<AssertionSemanticVersion> = fixture
        .connection
        .prepare("SELECT version_json FROM provenance_assertion_versions ORDER BY version_id")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|row| serde_json::from_str(&row.unwrap()).unwrap())
        .collect();
    let mut profiles = std::collections::BTreeSet::new();
    for fact in facts {
        let profile = &fact.definition().parser_id;
        if !["guest-linux-artifacts", "kubernetes-metadata"].contains(&profile.as_str()) {
            continue;
        }
        profiles.insert(profile.clone());
        let subject = EvidenceRef::assertion(fact.identity().clone()).unwrap();
        let subject_json = serde_json::to_string(&subject).unwrap();
        let page = service
            .get(
                &active,
                &EvidenceLineageRequestDto {
                    subject_json: subject_json.clone(),
                    direction: EvidenceLineageDirectionDto::Reverse,
                    relations: vec![],
                    max_depth: 1,
                    max_nodes: 32,
                    max_edges: 64,
                    page_size: 64,
                    page_bytes: 1024 * 1024,
                    include_execution: false,
                    cursor: None,
                },
            )
            .unwrap();
        let available = page
            .entries
            .iter()
            .find_map(|entry| match entry {
                EvidenceLineageEntryDto::Node {
                    reference_json,
                    availability_json,
                    ..
                } if *reference_json == subject_json => {
                    Some(serde_json::from_str::<EvidenceAvailability>(availability_json).unwrap())
                }
                _ => None,
            })
            .unwrap();
        assert!(available.is_available(), "{profile}: {available:?}");
    }
    assert_eq!(
        profiles,
        ["guest-linux-artifacts".into(), "kubernetes-metadata".into()].into()
    );
}

#[test]
fn member_metadata_waits_for_its_own_view_kv_evidence_and_preserves_an_independent_target() {
    use domain::structure::{CapabilityKind, TargetFailure};
    let fixture = Fixture::new();
    let member = layers::logical_source(
        &fixture,
        "member",
        &[("capture-note", b"scope-only dependency test")],
    );
    let other = layers::logical_source(
        &fixture,
        "other-member",
        &[("capture-note", b"independent capture")],
    );
    let control = layers::logical_source(
        &fixture,
        "control",
        &[("etc/kubernetes/manifests/kube-apiserver.yaml", MANIFEST)],
    );
    let mut request = fixture.request(vec![member.clone(), other.clone(), control.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request
        .analysis_profiles
        .extend(["ceph-osd-metadata".into(), "kubernetes-metadata".into()]);
    let scope = source_scope_id(&request).unwrap();
    let mut seeds = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &member,
        &scope,
        LayerAnalysisProfile::CephOsdMetadata,
        "osd-metadata",
    )
    .unwrap();
    seeds.retain(|entry| entry.capability.kind == CapabilityKind::MemberMetadata);
    seeds.extend(
        analysis_source_seeds(
            &fixture.connection,
            fixture.root.path(),
            &other,
            &scope,
            LayerAnalysisProfile::CephOsdMetadata,
            "osd-metadata",
        )
        .unwrap()
        .into_iter()
        .filter(|entry| entry.capability.kind == CapabilityKind::KvInventory),
    );
    seeds.extend(
        analysis_source_seeds(
            &fixture.connection,
            fixture.root.path(),
            &control,
            &scope,
            LayerAnalysisProfile::KubernetesMetadata,
            "control-plane",
        )
        .unwrap(),
    );
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_layer_analysis(&mut registry).unwrap();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "requirements",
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
    assert_eq!(report.pending_bindings, 1);
    assert_eq!(report.activities.len(), 1);
    assert_eq!(report.activities[0].state, ActivityState::Succeeded);
    assert_eq!(report.target_results.len(), 2);
    assert!(report.target_results.iter().any(|result| matches!(
        &result.error, Some(TargetFailure::MissingCapabilities { capabilities }) if capabilities == &std::collections::BTreeSet::from([CapabilityKind::KvInventory])
    )));
    assert_eq!(
        report.analysis_results.values().next().unwrap().profile_id,
        "kubernetes-metadata"
    );
}

#[test]
fn a_late_matching_evidence_reference_wakes_only_its_pending_native_analysis_candidate() {
    use domain::structure::{canonical_identity, CapabilityKind};
    use std::collections::BTreeMap;
    use structure_runtime::structure_runtime::frontier::PendingBindings;

    let fixture = Fixture::new();
    let capture = layers::logical_source(
        &fixture,
        "member-reference",
        &[("note.txt", b"member scope")],
    );
    let other =
        layers::logical_source(&fixture, "other-reference", &[("note.txt", b"other scope")]);
    let mut request = fixture.request(vec![capture.clone(), other.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request.analysis_profiles.insert("ceph-osd-metadata".into());
    let scope = source_scope_id(&request).unwrap();
    let references = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &capture,
        &scope,
        LayerAnalysisProfile::CephOsdMetadata,
        "osd-metadata",
    )
    .unwrap();
    let member = references
        .iter()
        .find(|entry| entry.capability.kind == CapabilityKind::MemberMetadata)
        .unwrap();
    let kv = references
        .iter()
        .find(|entry| entry.capability.kind == CapabilityKind::KvInventory)
        .unwrap();
    let unrelated = analysis_source_seeds(
        &fixture.connection,
        fixture.root.path(),
        &other,
        &scope,
        LayerAnalysisProfile::CephOsdMetadata,
        "osd-metadata",
    )
    .unwrap()
    .into_iter()
    .find(|entry| entry.capability.kind == CapabilityKind::KvInventory)
    .unwrap();
    let admitted = [&capture, &other]
        .into_iter()
        .map(|capture| {
            (
                canonical_identity("source-capture-v1", capture).unwrap(),
                capture.clone(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut index = CapabilityIndex::with_limits(8, 32).unwrap();
    index.publish(member.clone()).unwrap();
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_layer_analysis(&mut registry).unwrap();
    let handler = registry
        .get("ceph-osd-metadata", "analyze-published-native-state")
        .unwrap();
    let bind = |index: &CapabilityIndex| {
        handler
            .bind(&BindingContext {
                request: &request,
                changed: member,
                capabilities: index,
                admitted_captures: &admitted,
                source_queries: None,
            })
            .unwrap()
    };
    let BindingDecision::RequiresEvidence {
        candidate_id,
        prerequisites,
        result,
    } = bind(&index)
    else {
        panic!("the member reference requires its own KV reference");
    };
    assert_eq!(result.status, TargetStatus::NeedsEvidence);
    let target_id = result.target_id;
    let mut pending = PendingBindings::new(8).unwrap();
    pending
        .register(candidate_id.clone(), prerequisites)
        .unwrap();
    index.publish(unrelated.clone()).unwrap();
    assert!(pending.on_publish(&unrelated).unwrap().is_empty());
    assert!(matches!(
        bind(&index),
        BindingDecision::RequiresEvidence { .. }
    ));
    index.publish(kv.clone()).unwrap();
    assert_eq!(
        pending.on_publish(kv).unwrap(),
        [candidate_id.clone()].into_iter().collect()
    );
    let BindingDecision::Bound(definitions) = bind(&index) else {
        panic!("the exact evidence reference must bind the candidate");
    };
    assert_eq!(definitions.len(), 1);
    assert_eq!(definitions[0].subject.identity().unwrap(), target_id);
    assert_eq!(
        definitions[0].work.input_capability_versions,
        references
            .iter()
            .map(|entry| entry.capability.id.clone())
            .collect()
    );
    let first = definitions[0].key().unwrap();
    let BindingDecision::Bound(repeated) = bind(&index) else {
        unreachable!()
    };
    assert_eq!(repeated[0].key().unwrap(), first);
    assert_eq!(
        repeated[0].definition_digest().unwrap(),
        definitions[0].definition_digest().unwrap()
    );
    pending.remove(&candidate_id).unwrap();
    assert!(pending.on_publish(kv).unwrap().is_empty());
}
