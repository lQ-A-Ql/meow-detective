use super::{catalog_fixture as fixture, processing as support};
use crate as structure_runtime;

use domain::structure::{
    CapabilityIntegrity, CapabilityKind, CapabilityRef, ResourceKind, TargetFailure,
    VersionSelection,
};
use import_core::processing::ImportAnalysisMode;
use structure_runtime::structure_runtime::{BindingDecision, RuntimeError};

use fixture::Fixture;

#[path = "structure_native_processing_order.rs"]
mod publication_order;

#[test]
fn artifacts_archive_catalog_parents_without_namespace_traversal() {
    use crate::structure_runtime::{run, NativeProcessingSelection, RuntimeStart};
    use domain::evidence_lineage::{EvidenceKind, EvidenceRef, ReceiptRef};
    use domain::structure::StructureSubmission;
    use persistence_sqlite::repositories::EvidenceLineageRepo;

    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "archive-catalog-parent",
        domain::DataSourcePlatform::Linux,
        &[("home/analyst/.bash_history", b"whoami\npwd\n")],
    );
    let mut request = support::request(&fixture, &capture);
    request.analysis_profiles = ["native-artifacts".into()].into_iter().collect();
    let seed = support::seed(&fixture, &request, &capture);
    let registry = support::registry_for_selection(
        ImportAnalysisMode::MetadataOnly,
        Some(1),
        NativeProcessingSelection::Artifacts,
    );
    let owner = fixture.running(&request, "archive-catalog-parent");
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &submission,
            cancel: &fixture.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    let result = report
        .analysis_results
        .values()
        .find(|result| result.details["kind"] == "artifacts")
        .expect("artifact processing must complete");
    let generation = ReceiptRef::from_snapshot(&result.receipt)
        .unwrap()
        .generation()
        .clone();
    let reopened =
        persistence_sqlite::CaseReadSession::open(&fixture.root.path().join("app.db")).unwrap();
    let repo = EvidenceLineageRepo::new(&reopened);
    let archives = repo.archives(&fixture.case_id.0, i64::MAX as u64).unwrap();
    assert!(archives
        .iter()
        .all(|archive| archive.seal.kind != "namespace"));
    let archive = archives
        .iter()
        .find(|archive| archive.seal.receipt_id == result.receipt.id)
        .expect("artifact archive was registered without a namespace archive");
    let mut file_parents = 0;
    for ordinal in 1..=archive.seal.count {
        let proof = persistence_source::lineage_archive_inclusion_proof(
            fixture.root.path(),
            archive,
            ordinal,
        )
        .unwrap();
        let definition = proof.record.version.definition();
        for file in definition
            .fixed_inputs
            .iter()
            .filter(|r| r.kind() == EvidenceKind::File)
        {
            assert_eq!(file.generation(), Some(&generation));
            assert_eq!(
                repo.reference(&fixture.case_id.0, &file.canonical_id().unwrap())
                    .unwrap(),
                Some(
                    EvidenceRef::file(
                        generation.clone(),
                        domain::FileEntryId(file.local_id().unwrap().to_owned()),
                    )
                    .unwrap()
                )
            );
            file_parents += 1;
        }
    }
    assert!(file_parents >= 2);
}

#[test]
fn producer_policies_preserve_persisted_processing_identities() {
    use crate::runs::NativeProcessingKind as Kind;
    let extraction = analysis_core::analysis_service::analysis_extraction_policy_identity();
    for (kind, expected) in [
        (Kind::Graph, "source-file-graph-v1"),
        (Kind::Platform, "registered-platform-v1"),
        (Kind::Artifacts, extraction),
        (Kind::Email, extraction),
        (Kind::Plugins, "native-plugin-analysis-v1"),
        (Kind::Search, "complete-file-metadata-index-v3"),
        (Kind::Timeline, "macb-only-timeline-v2"),
        (Kind::Android, "android.system-packages.v1"),
    ] {
        assert_eq!(kind.producer_policy(), expected, "{kind:?}");
    }
}

#[test]
fn search_mode_and_worker_budget_are_bound_into_the_activity_identity() {
    let mut fixture = Fixture::new();
    let input = fixture.observed_directory("search-input");
    let request = support::request(&fixture, &input.capture);
    let entry = support::seed(&fixture, &request, &input.capture);
    let metadata = support::registry(ImportAnalysisMode::MetadataOnly, Some(8));
    let content = support::registry(ImportAnalysisMode::FullContent, Some(8));
    let first = support::bound(&metadata, "search", &request, &entry, &input.capture);
    let second = support::bound(&content, "search", &request, &entry, &input.capture);
    assert_ne!(first.key().unwrap(), second.key().unwrap());
    assert_eq!(first.parameters["settings"]["maxWorkers"], 1);
    assert_eq!(second.parameters["settings"]["analysisMode"], "fullContent");
    assert_eq!(
        first.work.policy_version,
        crate::runs::NativeProcessingKind::Search.producer_policy()
    );
    assert!(!metadata
        .descriptors()
        .iter()
        .any(|descriptor| descriptor.operation_id == "process-email"));
}

#[test]
fn unified_processing_orders_generation_writers_before_search_and_timeline() {
    let mut fixture = Fixture::new();
    let input = fixture.observed_directory("generation-writer-order");
    let request = support::request(&fixture, &input.capture);
    let entry = support::seed(&fixture, &request, &input.capture);
    let registry = support::registry(ImportAnalysisMode::MetadataOnly, Some(1));
    support::bound(&registry, "artifacts", &request, &entry, &input.capture);
    support::bound(&registry, "search", &request, &entry, &input.capture);
    let mut search_capability = entry.clone();
    search_capability
        .native_roles
        .insert("native-processing-search".into());
    search_capability
        .native_roles
        .insert("native-processing-timeline-input".into());
    search_capability.capability = CapabilityRef::new(
        search_capability.capability.target_id.clone(),
        search_capability.capability.view_id.clone(),
        CapabilityKind::Namespace,
        search_capability.capability.revision,
        CapabilityIntegrity::NativeVerified {
            verifier_id: "native-processing".into(),
            witness_sha256: "a".repeat(64),
        },
        search_capability.capability.coverage.clone(),
    )
    .unwrap();
    let owner = fixture.running(&request, "generation-writer-order");
    let timeline = support::bound_with_published(
        &fixture,
        &registry,
        "timeline",
        &request,
        &search_capability,
        &owner,
    );
    assert!(timeline.dependencies.is_empty());
}

#[test]
fn timeline_policy_is_bound_and_checked_before_actual_native_projection() {
    use crate::runs::TimelineProjectionPolicy;
    use structure_runtime::structure_runtime::{
        native_processing::{register_selected_native_processing, NativeProcessingSelection},
        ExecutableRegistry,
    };

    let mut fixture = Fixture::new();
    let input = fixture.observed_directory("timeline-policy");
    let mut request = support::request(&fixture, &input.capture);
    request.analysis_profiles = std::collections::BTreeSet::from(["native-timeline".into()]);
    let entry = support::seed(&fixture, &request, &input.capture);
    let policy = TimelineProjectionPolicy::default();
    let other = TimelineProjectionPolicy {
        workspace_kib: policy.workspace_kib - 128 * 1024,
    };
    let register = |projection_policy| {
        let mut registry = ExecutableRegistry::new(4).unwrap();
        register_selected_native_processing(
            &mut registry,
            vec![],
            structure_runtime::structure_runtime::native_processing::NativeProcessingSettings {
                analysis_mode: ImportAnalysisMode::MetadataOnly,
                max_workers: Some(1),
                projection_policy,
            },
            NativeProcessingSelection::Timeline,
            Default::default(),
            None,
        )
        .unwrap();
        registry
    };
    let registry = register(policy);
    let other_registry = register(other);
    let activity = support::bound(&registry, "timeline", &request, &entry, &input.capture);
    let other_activity = support::bound(
        &other_registry,
        "timeline",
        &request,
        &entry,
        &input.capture,
    );
    assert_ne!(activity.key().unwrap(), other_activity.key().unwrap());
    assert_eq!(
        activity.work.policy_version,
        crate::runs::NativeProcessingKind::Timeline.producer_policy()
    );
    assert_eq!(
        activity.parameters["settings"]["projectionPolicy"]["workspaceKiB"],
        policy.workspace_kib
    );
    let persisted = serde_json::from_slice::<
        structure_runtime::structure_runtime::ActivityDefinition,
    >(&serde_json::to_vec(&activity).unwrap())
    .unwrap();
    assert_eq!(persisted, activity);
    let owner = fixture.running(&request, "timeline-policy");
    fixture.admit(&owner, &activity);
    assert!(matches!(
        fixture.execute(&other_registry, &request, &owner, &persisted),
        Err(RuntimeError::InvalidDefinition)
    ));
    let output = fixture
        .execute(&registry, &request, &owner, &persisted)
        .unwrap();
    output.validate(&activity).unwrap();
    let result = output.analysis.unwrap();
    assert_eq!(
        result.details["details"]["projectionPolicy"]["workspaceKiB"],
        policy.workspace_kib
    );
    assert!(
        result.details["counts"]["timelineRecords"]
            .as_u64()
            .unwrap()
            > 0
    );
    let mut invalid = ExecutableRegistry::new(4).unwrap();
    assert!(matches!(
        register_selected_native_processing(
            &mut invalid,
            vec![],
            structure_runtime::structure_runtime::native_processing::NativeProcessingSettings {
                analysis_mode: ImportAnalysisMode::MetadataOnly,
                max_workers: Some(1),
                projection_policy: TimelineProjectionPolicy { workspace_kib: 0 },
            },
            NativeProcessingSelection::Timeline,
            Default::default(),
            None,
        ),
        Err(RuntimeError::InvalidRegistration)
    ));
}

#[test]
fn exact_view_selection_does_not_bind_another_source_catalog() {
    let mut fixture = Fixture::new();
    let first = fixture.observed_directory("selected");
    let second = fixture.observed_directory("other");
    let mut request = support::request(&fixture, &first.capture);
    request.source_scope.push(second.capture.clone());
    let selected = support::seed(&fixture, &request, &first.capture);
    let other = support::seed(&fixture, &request, &second.capture);
    request.version_selection = VersionSelection::Exact {
        view_id: selected.capability.view_id,
    };
    request.validate().unwrap();
    let registry = support::registry(ImportAnalysisMode::MetadataOnly, None);
    assert!(matches!(
        support::bind(&registry, "platform", &request, &other, &second.capture),
        BindingDecision::NotMatched
    ));
}

#[test]
fn expired_processing_deadline_preserves_the_existing_graph() {
    let mut fixture = Fixture::new();
    let input = fixture.observed_directory("deadline");
    let mut request = support::request(&fixture, &input.capture);
    request.resource_policy.deadline_unix_ms = Some(1);
    let entry = support::seed(&fixture, &request, &input.capture);
    let registry = support::registry(ImportAnalysisMode::MetadataOnly, None);
    let activity = support::bound(&registry, "graph", &request, &entry, &input.capture);
    let owner = fixture.running(&request, "deadline-processing");
    fixture.admit(&owner, &activity);
    let before = support::graph_count(&fixture, &input.capture);
    assert!(matches!(
        fixture.execute(&registry, &request, &owner, &activity),
        Err(RuntimeError::Target(TargetFailure::DeadlineExceeded))
    ));
    assert_eq!(support::graph_count(&fixture, &input.capture), before);
}

#[test]
fn processing_result_obeys_the_runtime_payload_budget() {
    let mut fixture = Fixture::new();
    let input = fixture.observed_directory("payload-limit");
    let mut request = support::request(&fixture, &input.capture);
    request.resource_policy.page_bytes = 1;
    let entry = support::seed(&fixture, &request, &input.capture);
    let registry = support::registry(ImportAnalysisMode::MetadataOnly, None);
    let activity = support::bound(&registry, "platform", &request, &entry, &input.capture);
    let owner = fixture.running(&request, "payload-processing");
    fixture.admit(&owner, &activity);
    assert!(matches!(
        fixture.execute(&registry, &request, &owner, &activity),
        Err(RuntimeError::Target(TargetFailure::ResourceLimit {
            resource: ResourceKind::Bytes,
            required,
            limit: 1,
        })) if required > 1
    ));
}

#[test]
fn changed_processing_settings_fail_before_the_native_graph_is_modified() {
    let mut fixture = Fixture::new();
    let input = fixture.observed_directory("changed-settings");
    let request = support::request(&fixture, &input.capture);
    let entry = support::seed(&fixture, &request, &input.capture);
    let registry = support::registry(ImportAnalysisMode::MetadataOnly, None);
    let activity = support::bound(&registry, "graph", &request, &entry, &input.capture);
    let mut changed_settings = activity.clone();
    changed_settings.parameters["settings"]["analysisMode"] = "fullContent".into();
    let mut changed_policy = activity;
    changed_policy.work.policy_version = "retired-graph-policy".into();
    let owner = fixture.running(&request, "changed-settings-processing");
    let before = support::graph_count(&fixture, &input.capture);
    for activity in [changed_settings, changed_policy] {
        fixture.admit(&owner, &activity);
        assert!(matches!(
            fixture.execute(&registry, &request, &owner, &activity),
            Err(RuntimeError::InvalidDefinition)
        ));
        assert_eq!(support::graph_count(&fixture, &input.capture), before);
    }
}

#[test]
fn derived_processing_rejects_a_catalog_without_an_explicit_platform_role() {
    let mut fixture = Fixture::new();
    let input = fixture.observed_directory("missing-platform");
    let request = support::request(&fixture, &input.capture);
    let mut entry = support::seed(&fixture, &request, &input.capture);
    assert!(entry.native_roles.remove("native-platform-linux"));
    let registry = support::registry(ImportAnalysisMode::MetadataOnly, None);
    for kind in ["artifacts", "platform"] {
        assert!(matches!(
            support::try_bind(&registry, kind, &request, &entry, &input.capture),
            Err(RuntimeError::InvalidDefinition)
        ));
    }
}

#[test]
fn derived_processing_rejects_multiple_explicit_platform_roles() {
    let mut fixture = Fixture::new();
    let input = fixture.observed_directory("conflicting-platforms");
    let request = support::request(&fixture, &input.capture);
    let mut entry = support::seed(&fixture, &request, &input.capture);
    assert!(entry.native_roles.remove("native-platform-linux"));
    let registry = support::registry(ImportAnalysisMode::MetadataOnly, None);
    for (first, second) in [
        ("linux", "windows"),
        ("linux", "android"),
        ("linux", "unknown"),
        ("windows", "android"),
        ("windows", "unknown"),
        ("android", "unknown"),
    ] {
        let mut conflicting = entry.clone();
        for platform in [first, second] {
            conflicting
                .native_roles
                .insert(format!("native-platform-{platform}"));
        }
        assert!(matches!(
            support::try_bind(
                &registry,
                "artifacts",
                &request,
                &conflicting,
                &input.capture
            ),
            Err(RuntimeError::InvalidDefinition)
        ));
    }
}

#[test]
fn persisted_processing_parameters_require_an_explicit_platform_role() {
    let mut fixture = Fixture::new();
    let input = fixture.observed_directory("missing-parameter-platform");
    let request = support::request(&fixture, &input.capture);
    let entry = support::seed(&fixture, &request, &input.capture);
    let registry = support::registry(ImportAnalysisMode::MetadataOnly, None);
    let mut activity = support::bound(&registry, "graph", &request, &entry, &input.capture);
    let roles = activity.parameters["nativeRoles"].as_array_mut().unwrap();
    roles.retain(|role| role.as_str() != Some("native-platform-linux"));
    let owner = fixture.running(&request, "missing-platform-processing");
    fixture.admit(&owner, &activity);
    let before = support::graph_count(&fixture, &input.capture);
    assert!(matches!(
        fixture.execute(&registry, &request, &owner, &activity),
        Err(RuntimeError::InvalidDefinition)
    ));
    assert_eq!(support::graph_count(&fixture, &input.capture), before);
}

#[test]
fn actual_wtmp_failure_and_search_skip_have_independent_processing_completeness() {
    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "processing-completeness",
        domain::DataSourcePlatform::Linux,
        &[
            ("var/log/wtmp", &[0xff; 384]),
            ("home/analyst/.bash_history", b"whoami\n"),
            ("data.bin", &[0; 512]),
        ],
    );
    let request = support::request(&fixture, &capture);
    let entry = support::seed(&fixture, &request, &capture);
    let registry = support::registry(ImportAnalysisMode::MetadataOnly, Some(1));
    let artifacts = support::bound(&registry, "artifacts", &request, &entry, &capture);
    let owner = fixture.running(&request, "actual-processing-completeness");
    fixture.admit(&owner, &artifacts);
    let output = fixture
        .execute(&registry, &request, &owner, &artifacts)
        .unwrap();
    output.validate(&artifacts).unwrap();
    let analysis = output.analysis.as_ref().unwrap();
    assert_eq!(analysis.processing_complete().unwrap(), Some(false));
    assert!(analysis.details["counts"]["failedInputs"].as_u64().unwrap() > 0);
    let stored = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &capture.source,
        &analysis.receipt.id,
    )
    .unwrap();
    assert_eq!(stored.output, analysis.details);
    let mut search_request = request.clone();
    search_request.analysis_profiles = std::collections::BTreeSet::from(["native-search".into()]);
    let search_registry = support::registry_for_selection(
        ImportAnalysisMode::FullContent,
        Some(1),
        structure_runtime::structure_runtime::native_processing::NativeProcessingSelection::Search,
    );
    let search = support::bound(
        &search_registry,
        "search",
        &search_request,
        &entry,
        &capture,
    );
    fixture.admit(&owner, &search);
    let output = fixture
        .execute(&search_registry, &search_request, &owner, &search)
        .unwrap();
    output.validate(&search).unwrap();
    let analysis = output.analysis.as_ref().unwrap();
    assert_eq!(analysis.processing_complete().unwrap(), Some(true));
    assert!(
        analysis.details["details"]["content"]["skippedCount"]
            .as_u64()
            .unwrap()
            > 0
    );
}

#[test]
fn no_windows_artifact_candidates_produce_a_complete_actual_processing_result() {
    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "no-artifact-candidates",
        domain::DataSourcePlatform::Windows,
        &[("data.bin", &[0; 512])],
    );
    let request = support::request(&fixture, &capture);
    let entry = support::seed(&fixture, &request, &capture);
    let registry = support::registry(ImportAnalysisMode::MetadataOnly, Some(1));
    let activity = support::bound(&registry, "artifacts", &request, &entry, &capture);
    let owner = fixture.running(&request, "no-candidates-processing");
    fixture.admit(&owner, &activity);
    let output = fixture
        .execute(&registry, &request, &owner, &activity)
        .unwrap();
    output.validate(&activity).unwrap();
    let analysis = output.analysis.as_ref().unwrap();
    assert_eq!(analysis.processing_complete().unwrap(), Some(true));
    assert_eq!(analysis.details["counts"]["scannedInputs"], 0);
}

#[test]
fn explicit_namespace_targets_keep_complete_results_when_unrelated_linux_processing_is_incomplete()
{
    use crate::runs::execute_native_processing;
    use crate::runs::NativeProcessingKind;
    use crate::runs::NativeProcessingRequest;
    use std::collections::BTreeSet;
    use structure_runtime::structure_runtime::{
        native_catalog::{published_source_seed, register_published_catalog},
        native_processing::{register_selected_native_processing, NativeProcessingSelection},
        run, source_scope_id, ExecutableRegistry, RuntimeStart,
    };

    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "explicit-targets-linux",
        domain::DataSourcePlatform::Linux,
        &[
            ("var/log/wtmp", &[0xff; 384]),
            ("one/a.txt", b"first namespace"),
            ("two/b.txt", b"second namespace"),
            ("home/analyst/.bash_history", b"whoami\n"),
        ],
    );
    let parser = execute_native_processing(NativeProcessingRequest {
        case_conn: &mut fixture.connection,
        case_root: fixture.root.path(),
        capture: capture.clone(),
        scope: source_kernel::source_runtime::acquire_published_scope(
            fixture.root.path(),
            &capture.source,
        )
        .unwrap(),
        cancel: fixture.cancel.clone(),
        run_budget: source_kernel::resources::current_pool(),
        kind: NativeProcessingKind::Artifacts,
        analysis_mode: ImportAnalysisMode::MetadataOnly,
        projection_policy: Default::default(),
        max_workers: Some(1),
        read_runtime: Default::default(),
        run_id: "independent-parser",
        progress: None,
    })
    .unwrap();
    assert!(!parser.is_complete());
    assert!(parser.counts.failed_inputs > 0);
    let locator = import_core::catalog::published_namespace_locator(
        fixture.root.path(),
        &capture.source,
        512,
        1024 * 1024,
    )
    .unwrap();
    let mut snapshot = locator.open(fixture.root.path()).unwrap();
    let entries = snapshot.page(None).unwrap().entries;
    let mut request = support::request(&fixture, &capture);
    request.targets = ["one", "two"]
        .into_iter()
        .map(|name| {
            let entry = entries.iter().find(|entry| entry.name == name).unwrap();
            domain::structure::TargetSelector::Namespace {
                view_id: domain::structure::canonical_identity(
                    "registered-source-view-v1",
                    &capture,
                )
                .unwrap(),
                namespace_snapshot: locator.snapshot_id.clone(),
                root_id: entry.id.0.clone(),
                query: locator.query(),
            }
        })
        .collect();
    let expected = request
        .targets
        .iter()
        .map(|target| target.identity().unwrap())
        .collect::<BTreeSet<_>>();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_published_catalog(&mut registry).unwrap();
    register_selected_native_processing(
        &mut registry,
        vec![],
        structure_runtime::structure_runtime::native_processing::NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: Some(1),
            projection_policy: Default::default(),
        },
        NativeProcessingSelection::All,
        Default::default(),
        None,
    )
    .unwrap();
    let seed = published_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let owner = fixture.running(&request, "explicit-namespace-processing");
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &fixture.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(
        report
            .target_results
            .iter()
            .map(|result| result.target_id.clone())
            .collect::<BTreeSet<_>>(),
        expected
    );
    assert!(report
        .target_results
        .iter()
        .all(|result| result.status == domain::structure::TargetStatus::Verified));
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == domain::structure::ActivityState::Succeeded));
    assert!(report.analysis_results.is_empty());
    assert!(!report.goals_complete());
    let analysis_goals = report
        .goal_results
        .iter()
        .filter(|result| result.goal == domain::structure::StructureGoal::Analyze)
        .collect::<Vec<_>>();
    assert_eq!(analysis_goals.len(), 2);
    assert!(
        analysis_goals.iter().all(|result| {
            result.status == domain::structure::TargetStatus::NeedsEvidence
                && result.work_keys.is_empty()
                && result.evidence_ids.is_empty()
                && result.error
                    == Some(domain::structure::StructureGoalFailure::Target {
                        failure: TargetFailure::MissingCapabilities {
                            capabilities: [domain::structure::CapabilityKind::Namespace]
                                .into_iter()
                                .collect(),
                        },
                    })
        }),
        "{analysis_goals:#?}"
    );
}
#[test]
fn coordinator_native_artifacts_publishes_single_verifiable_result_after_case_reopen() {
    use crate::structure_runtime::{run, NativeProcessingSelection, RuntimeStart};
    use domain::structure::{ActivityState, StructureSubmission};
    use persistence_sqlite::repositories::{
        EvidenceLineageRepo, StoredStructureReceipt, StructureReceiptPageRequest,
        StructureReceiptRepo, StructureReceiptScope,
    };

    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "coordinator-reopen",
        domain::DataSourcePlatform::Linux,
        &[
            ("home/analyst/.bash_history", b"whoami\npwd\n"),
            (
                "var/log/messages",
                b"2026-11-29T00:00:00Z host app: started\n",
            ),
        ],
    );
    let mut request = support::request(&fixture, &capture);
    request.analysis_profiles = ["native-artifacts".into()].into_iter().collect();
    let seed = support::seed(&fixture, &request, &capture);
    let registry = support::registry_for_selection(
        ImportAnalysisMode::MetadataOnly,
        None,
        NativeProcessingSelection::Artifacts,
    );
    let owner = fixture.running(&request, "coordinator-reopen");
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &submission,
            cancel: &fixture.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == ActivityState::Succeeded));
    let artifacts = report
        .analysis_results
        .values()
        .filter(|result| result.details["kind"] == "artifacts")
        .collect::<Vec<_>>();
    assert_eq!(artifacts.len(), 1);
    let result = artifacts[0];
    assert_eq!(result.processing_complete().unwrap(), Some(true));
    assert!(
        result.details["counts"]["artifactRecords"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(result.details["counts"]["retryableFailures"], 0);

    drop(fixture.connection);
    let reopened =
        persistence_sqlite::CaseReadSession::open(&fixture.root.path().join("app.db")).unwrap();
    let scope = StructureReceiptScope {
        owner: owner.clone(),
        source_revision: capture.source.clone(),
    };
    let receipts = StructureReceiptRepo::new(&reopened)
        .list(&scope, StructureReceiptPageRequest::default())
        .unwrap();
    assert_eq!(receipts.entries.len(), 1);
    assert_eq!(
        receipts.entries[0],
        StoredStructureReceipt::Snapshot(result.receipt.clone())
    );
    let stored = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &capture.source,
        &result.receipt.id,
    )
    .unwrap();
    assert_eq!(stored.receipt, result.receipt);
    assert_eq!(stored.reference, result.storage);
    assert_eq!(stored.output, result.details);

    let archives = EvidenceLineageRepo::new(&reopened)
        .archives(&fixture.case_id.0, i64::MAX as u64)
        .unwrap()
        .into_iter()
        .filter(|archive| archive.seal.receipt_id == result.receipt.id)
        .collect::<Vec<_>>();
    assert_eq!(archives.len(), 1);
    for ordinal in 1..=archives[0].seal.count {
        persistence_source::lineage_archive_inclusion_proof(
            fixture.root.path(),
            &archives[0],
            ordinal,
        )
        .unwrap();
    }
}

#[test]
fn coordinator_admission_exhaustion_logs_sanitized_backoff_and_publishes_nothing() {
    use crate::structure_runtime::{
        run, run_resources::RunResourceError, ActivityDefinition, ActivityOutput, BindingContext,
        BindingDecision, ExecutableDescriptor, ExecutableRegistry, ExecutionContext, RuntimeStart,
        StructureOperation,
    };
    use domain::structure::{
        ActivityState, ActivitySubject, OrderingRequirement, StructureStage, StructureSubmission,
        WorkIdentity,
    };
    use persistence_sqlite::repositories::{
        EvidenceLineageRepo, StructureReceiptPageRequest, StructureReceiptRepo,
        StructureReceiptScope,
    };
    use source_kernel::resources::ResourceError;
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};

    struct WarnCapture(Arc<Mutex<Vec<String>>>);
    impl tracing::Subscriber for WarnCapture {
        fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
            *metadata.level() <= tracing::Level::WARN
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            struct Formatter(String);
            impl tracing::field::Visit for Formatter {
                fn record_debug(
                    &mut self,
                    field: &tracing::field::Field,
                    value: &dyn std::fmt::Debug,
                ) {
                    self.0.push_str(&format!("{}={value:?} ", field.name()));
                }
            }
            let mut formatter = Formatter(String::new());
            event.record(&mut formatter);
            self.0.lock().unwrap().push(formatter.0);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    struct AlwaysBusyOperation {
        input_kind: CapabilityKind,
        input_role: String,
    }
    impl StructureOperation for AlwaysBusyOperation {
        fn descriptor(&self) -> ExecutableDescriptor {
            ExecutableDescriptor {
                adapter_id: "busy-test-adapter".into(),
                adapter_version: "1".into(),
                operation_id: "always-busy".into(),
                stage: StructureStage::ReadVerification,
                input_kind: self.input_kind,
                input_role: self.input_role.clone(),
            }
        }
        fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
            let capture = context
                .source_capture_for_view(&context.changed.capability.view_id)?
                .cloned()
                .ok_or(RuntimeError::InvalidDefinition)?;
            let subject = ActivitySubject::Source { capture };
            Ok(BindingDecision::Bound(vec![ActivityDefinition {
                work: WorkIdentity {
                    adapter_id: "busy-test-adapter".into(),
                    adapter_version: "1".into(),
                    operation_id: "always-busy".into(),
                    goal_id: "busy-check".into(),
                    input_capability_versions: BTreeSet::from([context
                        .changed
                        .capability
                        .id
                        .clone()]),
                    selector_sha256: subject.selector_digest().unwrap(),
                    version_witness_sha256: domain::structure::canonical_identity_digest(
                        "busy-admission-input-v1",
                        &context.changed.capability,
                    )?,
                    scope_witness_sha256: domain::structure::canonical_identity_digest(
                        "binding-scope-v1",
                        &context.changed.scope_id,
                    )?,
                    ordering: OrderingRequirement::Unordered,
                    policy_version: "1".into(),
                },
                subject,
                stage: StructureStage::ReadVerification,
                scope_id: context.changed.scope_id.clone(),
                required_capabilities: BTreeSet::from([self.input_kind]),
                requested_coverage: None,
                dependencies: BTreeSet::new(),
                parameters: serde_json::Value::Null,
            }]))
        }
        fn execute(
            &self,
            _: &ActivityDefinition,
            _: &ExecutionContext<'_>,
        ) -> Result<ActivityOutput, RuntimeError> {
            Err(RuntimeError::Resources(RunResourceError::Admission(
                ResourceError::Busy,
            )))
        }
    }

    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "coordinator-busy",
        domain::DataSourcePlatform::Linux,
        &[("home/analyst/.bash_history", b"whoami\n")],
    );
    let request = support::request(&fixture, &capture);
    let seed = support::seed(&fixture, &request, &capture);
    let mut registry = ExecutableRegistry::new(4).unwrap();
    registry
        .register(Box::new(AlwaysBusyOperation {
            input_kind: seed.capability.kind,
            input_role: seed.native_roles.iter().next().unwrap().clone(),
        }))
        .unwrap();
    let owner = fixture.running(&request, "coordinator-busy");
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let warnings = Arc::new(Mutex::new(Vec::<String>::new()));
    let report = tracing::subscriber::with_default(WarnCapture(warnings.clone()), || {
        run(
            RuntimeStart {
                connection: &mut fixture.connection,
                case_root: fixture.root.path(),
                request: &request,
                registry: &registry,
                owner: &owner,
                submission: &submission,
                cancel: &fixture.cancel,
            },
            vec![seed],
            vec![],
        )
    })
    .unwrap();
    assert_eq!(report.activities.len(), 1);
    assert_eq!(report.activities[0].state, ActivityState::Failed);
    assert_eq!(
        report.activities[0].failure.as_ref(),
        Some(&TargetFailure::IoUnavailable)
    );
    let captured = warnings.lock().unwrap();
    let root_text = fixture.root.path().display().to_string();
    assert!(
        captured.iter().any(|line| {
            line.contains("reason=\"admission_backoff_exhausted\"")
                && line.contains("attempts=8")
                && !line.contains(&root_text)
        }),
        "missing sanitized backoff exhaustion warning: {captured:?}"
    );
    let reopened =
        persistence_sqlite::CaseReadSession::open(&fixture.root.path().join("app.db")).unwrap();
    let scope = StructureReceiptScope {
        owner,
        source_revision: capture.source,
    };
    assert!(StructureReceiptRepo::new(&reopened)
        .list(&scope, StructureReceiptPageRequest::default())
        .unwrap()
        .entries
        .is_empty());
    assert!(EvidenceLineageRepo::new(&reopened)
        .archives(&fixture.case_id.0, i64::MAX as u64)
        .unwrap()
        .is_empty());
}

use super::runtime_report_test_ext::RuntimeReportTestExt;
