use super::catalog_fixture as fixture;
use crate as structure_runtime;
use crate::tests::{analysis_results, discovery_fixture as discovery, fixture as raw_fixture};
#[path = "../support/partial_analysis_lineage.rs"]
mod partial_lineage;
use super::{processing as support, runs};

use std::collections::BTreeSet;
use std::sync::Arc;

use domain::structure::{
    canonical_identity, ByteRange, SourceCaptureRef, StructureGoal, StructureGoalFailure,
    StructureRequest, TargetSelector, TargetStatus,
};
use import_core::import_analysis::ImportAnalysisMode;
use structure_runtime::structure_runtime::{
    goal_requirements::{
        register_requested_analysis, requested_layer_analysis_seeds, validate_analysis_profiles,
        AnalysisProfileError,
    },
    native_catalog::{published_source_seed, register_published_catalog},
    native_processing::NativeProcessingSettings,
    registered_registry, registered_source_seed, run, source_scope_id, ExecutableRegistry,
    RuntimeReport, RuntimeStart,
};

use fixture::Fixture;

fn registry(request: &StructureRequest, register_processing: bool) -> ExecutableRegistry {
    let mut registry = ExecutableRegistry::new(32).unwrap();
    register_published_catalog(&mut registry).unwrap();
    if register_processing {
        register_requested_analysis(
            &mut registry,
            &request.goals,
            &request.analysis_profiles,
            vec![],
            NativeProcessingSettings {
                analysis_mode: ImportAnalysisMode::MetadataOnly,
                max_workers: Some(1),
                projection_policy: Default::default(),
            },
            Default::default(),
            None,
        )
        .unwrap();
    }
    registry
}

fn execute(
    fixture: &mut Fixture,
    request: &StructureRequest,
    capture: &SourceCaptureRef,
    register_processing: bool,
) -> RuntimeReport {
    let registry = registry(request, register_processing);
    let seed = published_source_seed(
        &fixture.connection,
        capture,
        &source_scope_id(request).unwrap(),
    )
    .unwrap();
    let owner = fixture.running(request, "goals");
    run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(request).unwrap(),
            cancel: &fixture.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap()
}

fn full_namespace(fixture: &Fixture, capture: &SourceCaptureRef) -> TargetSelector {
    let locator = import_core::native_catalog_service::published_namespace_locator(
        fixture.root.path(),
        &capture.source,
        512,
        1024 * 1024,
    )
    .unwrap();
    TargetSelector::Namespace {
        view_id: canonical_identity("registered-source-view-v1", capture).unwrap(),
        namespace_snapshot: locator.snapshot_id.clone(),
        root_id: canonical_identity(
            "native-catalog-namespace-root-v1",
            &(capture, &locator.snapshot_id),
        )
        .unwrap(),
        query: locator.query(),
    }
}

#[test]
fn unknown_profiles_are_rejected_individually_and_native_conflicts_are_preserved() {
    for profiles in [
        BTreeSet::from(["unknown-profile".into()]),
        BTreeSet::from(["native-import".into(), "unknown-profile".into()]),
    ] {
        assert!(matches!(
            validate_analysis_profiles(&BTreeSet::from([StructureGoal::Analyze]), &profiles),
            Err(AnalysisProfileError::UnknownProfile { .. })
        ));
    }
    assert!(matches!(
        validate_analysis_profiles(
            &BTreeSet::from([StructureGoal::Analyze]),
            &BTreeSet::from(["native-import".into(), "native-artifacts".into()])
        ),
        Err(AnalysisProfileError::ConflictingNativeProfiles)
    ));
}

#[test]
fn actual_range_stays_verified_when_analyze_and_export_have_named_gaps() {
    let mut fixture = raw_fixture::Fixture::new();
    let capture = fixture.source("range-goals", b"actual read-only evidence bytes");
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = BTreeSet::from([
        StructureGoal::RangeRead,
        StructureGoal::Analyze,
        StructureGoal::Export,
    ]);
    request.analysis_profiles.insert("native-timeline".into());
    request.targets = vec![TargetSelector::Block {
        view_id: canonical_identity("registered-source-view-v1", &capture).unwrap(),
        range: ByteRange::new(0, 10).unwrap(),
    }];
    let owner = runs::running(&fixture.connection, &request, "goals", "attempt", "owner");
    let registry = registered_registry().unwrap();
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &Arc::default(),
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    let range = report
        .goal_results
        .iter()
        .find(|row| row.goal == StructureGoal::RangeRead)
        .unwrap();
    assert_eq!(range.status, TargetStatus::Verified);
    assert!(!range.evidence_ids.is_empty());
    assert!(report.goal_results.iter().any(|row| {
        row.profile_id.as_deref() == Some("native-timeline")
            && row.error == Some(StructureGoalFailure::UnsupportedScope)
    }));
    assert!(report.goal_results.iter().any(|row| {
        row.goal == StructureGoal::Export
            && row.error == Some(StructureGoalFailure::UnsupportedGoal)
    }));
    assert!(!report.goals_complete());
    assert!(report.has_verified_goals());
}

#[test]
fn a_published_namespace_cannot_complete_analysis_without_its_registered_producer() {
    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "missing-producer",
        domain::DataSourcePlatform::Windows,
        &[("notes.txt", b"actual namespace")],
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::NamespaceQuery, StructureGoal::Analyze]);
    request.targets = vec![full_namespace(&fixture, &capture)];
    request.analysis_profiles.insert("native-timeline".into());
    let report = execute(&mut fixture, &request, &capture, false);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    let analysis = report
        .goal_results
        .iter()
        .find(|row| row.goal == StructureGoal::Analyze)
        .unwrap();
    assert!(matches!(
        analysis.error,
        Some(StructureGoalFailure::MissingProducer { .. })
    ));
    assert!(analysis.evidence_ids.is_empty());
    assert!(!report.goals_complete());
}

#[test]
fn analyze_without_targets_uses_actual_windows_timeline_output() {
    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "timeline-only",
        domain::DataSourcePlatform::Windows,
        &[("notes.txt", b"actual timeline input")],
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::Analyze]);
    request.analysis_profiles.insert("native-timeline".into());
    request.validate().unwrap();
    let report = execute(&mut fixture, &request, &capture, true);
    assert!(report.goals_complete());
    assert_eq!(report.goal_results.len(), 1);
    let row = &report.goal_results[0];
    assert_eq!(row.profile_id.as_deref(), Some("native-timeline"));
    assert_eq!(row.work_keys.len(), 1);
    let output = &report.analysis_results[row.work_keys.iter().next().unwrap()];
    assert_eq!(output.details["kind"], "timeline");
    assert!(row.evidence_ids.contains(&output.receipt.id));
    assert_eq!(output.source_revision, capture.source);
    let stored = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &capture.source,
        &output.receipt.id,
    )
    .unwrap();
    assert_eq!(stored.output, output.details);
    report
        .goal_completion_metadata()
        .unwrap()
        .validate()
        .unwrap();
}

#[test]
fn complete_native_import_merges_actual_producers_across_retired_windows() {
    assert_native_import_windows(false);
}

#[test]
fn incomplete_native_import_keeps_its_actual_failure_across_retired_windows() {
    assert_native_import_windows(true);
}

fn assert_native_import_windows(incomplete: bool) {
    let mut fixture = Fixture::new();
    let mut files: Vec<(&str, &[u8])> = vec![
        ("home/analyst/.bash_history", b"whoami\n"),
        ("etc/kubernetes/manifests/kube-apiserver.yaml", b"apiVersion: v1\nkind: Pod\nmetadata:\n  name: kube-apiserver\nspec:\n  containers:\n    - name: apiserver\n      image: registry.k8s.io/kube-apiserver:v1.31.0\n"),
    ];
    if incomplete {
        files.push(("var/log/wtmp", &[0xff; 384]));
    }
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "native-window-goals",
        domain::DataSourcePlatform::Linux,
        &files,
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request.analysis_profiles.insert("native-import".into());
    request.resource_policy.active_work_items = 8;
    request.resource_policy.page_rows = 1;
    if incomplete {
        let mut target = full_namespace(&fixture, &capture);
        let TargetSelector::Namespace { query, .. } = &mut target else {
            panic!("full namespace selector required");
        };
        query.page_size = request.resource_policy.page_rows;
        request.targets = vec![target];
        request.goals.remove(&StructureGoal::Inventory);
        request.goals.insert(StructureGoal::NamespaceQuery);
    }
    let owner = fixture.running(&request, "native-window-goals");
    let registry = registry(&request, true);
    let submission = domain::structure::StructureSubmission::from_registered(&request).unwrap();
    let execute = |connection: &mut persistence_sqlite::CaseWriteSession, stage| {
        let seed =
            published_source_seed(&*connection, &capture, &source_scope_id(&request).unwrap())
                .unwrap();
        run(
            RuntimeStart {
                connection,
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
        .unwrap_or_else(|error| panic!("{stage}: {error:?}"))
    };
    let report = execute(&mut fixture.connection, "initial execution");
    assert_eq!(report.failed_activity_count, 0, "{:?}", report.goal_results);
    assert!(report.activity_count > report.activities.len() as u64);
    assert!(report.resident_window.peak_activities <= 8);
    let processing = analysis_results::read(
        &fixture.connection,
        fixture.root.path(),
        &owner,
        "native-processing",
    );
    assert_eq!(processing.len(), 5);
    if incomplete {
        partial_lineage::assert_failed_file_preserves_namespace(
            &fixture.connection,
            fixture.root.path(),
            &capture,
            processing
                .iter()
                .find(|result| result.output["kind"] == "artifacts")
                .unwrap(),
        );
    }
    let metadata = analysis_results::read(
        &fixture.connection,
        fixture.root.path(),
        &owner,
        "kubernetes-metadata",
    );
    assert_eq!(metadata.len(), 1);
    let expected = processing
        .iter()
        .chain(&metadata)
        .map(|result| result.receipt.id.clone())
        .collect::<BTreeSet<_>>();
    let goal = report
        .goal_results
        .iter()
        .find(|result| result.goal == StructureGoal::Analyze)
        .unwrap();
    assert_eq!(
        goal.work_keys.len(),
        6,
        "{}",
        goal_retirement_diagnostics(&fixture.connection, &owner, &report)
    );
    assert_eq!(goal.evidence_ids, expected);
    assert_eq!(
        goal.status,
        if incomplete {
            TargetStatus::Partial
        } else {
            TargetStatus::Verified
        }
    );
    assert_eq!(
        goal.error,
        incomplete.then_some(StructureGoalFailure::IncompleteOutput)
    );
    let restored = execute(&mut fixture.connection, "persisted recovery");
    assert_eq!(
        restored.goal_results,
        report.goal_results,
        "initial={}\nrestored={}",
        goal_retirement_diagnostics(&fixture.connection, &owner, &report),
        goal_retirement_diagnostics(&fixture.connection, &owner, &restored)
    );
    assert_eq!(restored.failed_activity_count, 0);
    let runs = persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
        &fixture.connection,
    );
    runs.record_goal_results(&owner, &restored.goal_completion_metadata().unwrap())
        .unwrap();
    let state = if incomplete {
        domain::structure::RunState::Partial
    } else {
        domain::structure::RunState::Succeeded
    };
    if incomplete {
        assert!(matches!(
            runs.transition(&owner, domain::structure::RunState::Running, state),
            Err(
                persistence_sqlite::repositories::structure_run_repo::RunRepoError::Invalid(
                    "selected target has no persisted result"
                )
            )
        ));
    }
    for target in &restored.target_results {
        runs.record_target(&owner, target).unwrap();
    }
    runs.transition(&owner, domain::structure::RunState::Running, state)
        .unwrap();
    assert_eq!(runs.get(&owner.key).unwrap().unwrap().state, state);
}

fn goal_retirement_diagnostics(
    connection: &persistence_sqlite::CaseWriteSession,
    owner: &domain::structure::RunOwner,
    report: &RuntimeReport,
) -> String {
    use persistence_sqlite::repositories::structure_run_repo::{RunPageRequest, StructureRunRepo};
    let repository = StructureRunRepo::new(connection);
    let mut activities = Vec::new();
    let mut cursor = None;
    loop {
        let page = repository
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    limit: 64,
                    max_bytes: 4 * 1024 * 1024,
                    cursor,
                },
            )
            .unwrap();
        for stored in page.entries {
            let record = stored.registration.activity;
            let definition = stored.registration.definition;
            activities.push(serde_json::json!({
                "key": record.work_key, "target": record.target_id, "state": record.state,
                "receipt": record.output_receipt, "adapter": definition["work"]["adapterId"],
                "operation": definition["work"]["operationId"], "subject": definition["subject"],
                "source": definition["parameters"]["source"],
                "input": definition["parameters"]["input"],
                "resident": report.activities.iter().any(|activity| activity.work_key == record.work_key),
                "residentAnalysis": report.analysis_results.contains_key(&record.work_key),
            }));
        }
        cursor = page.next_cursor;
        if cursor.is_none() || activities.len() >= 64 {
            break;
        }
    }
    let mut windows = Vec::new();
    let mut cursor = None;
    loop {
        let page = repository
            .list_window_outputs(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    limit: 64,
                    max_bytes: 4 * 1024 * 1024,
                    cursor,
                },
            )
            .unwrap();
        for window in page.entries {
            windows.push(serde_json::json!({ "goals": window["goals"], "targets": window["targets"], "unavailable": window["unavailable"] }));
        }
        cursor = page.next_cursor;
        if cursor.is_none() || windows.len() >= 64 {
            break;
        }
    }
    serde_json::json!({"goals":report.goal_results,"activities":activities,"windows":windows})
        .to_string()
}

#[test]
fn unknown_platform_is_rejected_before_a_native_catalog_is_registered() {
    use domain::{DataSourceKind, DataSourcePlatform};
    use import_core::import_precheck::{
        prepare_import_source_config_with_kind, ImportSourceConfigError,
    };

    let fixture = Fixture::new();
    let path = fixture.root.path().join("unspecified-platform");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("notes.txt"), b"actual catalog input").unwrap();
    assert!(matches!(
        prepare_import_source_config_with_kind(
            path.to_str().unwrap(),
            DataSourcePlatform::Unknown,
            None,
            Some(DataSourceKind::LogicalDirectory),
        ),
        Err(ImportSourceConfigError::UnsupportedPlatform)
    ));
    assert!(matches!(
        evidence_access::datasource_service::attach_data_source_with_storage(
            &fixture.connection,
            &fixture.case_id,
            "unspecified-platform",
            &path,
            DataSourceKind::LogicalDirectory,
            DataSourcePlatform::Unknown,
            None,
        ),
        Err(evidence_access::datasource_service::DataSourceError::UnsupportedPlatform(_))
    ));
    assert!(persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(
        &fixture.connection,
    )
    .find_by_case(&fixture.case_id)
    .unwrap()
    .is_empty());
    assert!(!fixture.root.path().join("sources").exists());
}

#[test]
fn a_requested_layer_profile_reuses_real_seed_and_kubernetes_parser_output() {
    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "kubernetes",
        domain::DataSourcePlatform::Windows,
        &[("etc/kubernetes/manifests/kube-apiserver.yaml",
            b"apiVersion: v1\nkind: Pod\nmetadata:\n  name: kube-apiserver\nspec:\n  containers:\n    - name: apiserver\n      image: registry.k8s.io/kube-apiserver:v1.31.0\n")],
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::Analyze]);
    request
        .analysis_profiles
        .insert("kubernetes-metadata".into());
    let seeds = requested_layer_analysis_seeds(
        &fixture.connection,
        fixture.root.path(),
        &request,
        std::slice::from_ref(&capture),
    )
    .unwrap();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_requested_analysis(
        &mut registry,
        &request.goals,
        &request.analysis_profiles,
        vec![],
        NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: Some(1),
            projection_policy: Default::default(),
        },
        Default::default(),
        None,
    )
    .unwrap();
    assert!(registry
        .get("kubernetes-metadata", "analyze-published-native-state")
        .is_some());
    assert!(registry
        .get("guest-linux-artifacts", "analyze-published-native-state")
        .is_none());
    let owner = fixture.running(&request, "requested-layer");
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
        seeds,
        vec![],
    )
    .unwrap();
    assert!(report.goals_complete());
    let output = report.analysis_results.values().next().unwrap();
    assert_eq!(output.profile_id, "kubernetes-metadata");
    assert!(serde_json::to_string(&output.details)
        .unwrap()
        .contains("kube-apiserver"));
    assert!(report.goal_results[0]
        .evidence_ids
        .contains(&output.receipt.id));
}

#[test]
fn automatic_btrfs_members_analyze_the_actual_derived_namespace() {
    let mut fixture = Fixture::new();
    let captures = discovery::images(&mut fixture, "btrfs-pool/raid1", "member", 2);
    let mut request = fixture.request(captures.clone());
    request.resource_policy.active_work_items = 16;
    request.resource_policy.page_rows = 1;
    request.resource_policy.readers = 4;
    request.resource_policy.handles = 64;
    request.goals.insert(StructureGoal::Analyze);
    request.analysis_profiles.insert("native-import".into());
    let mut registry = ExecutableRegistry::new(64).unwrap();
    structure_runtime::structure_runtime::native_discovery::register_native_discovery(
        &mut registry,
    )
    .unwrap();
    register_published_catalog(&mut registry).unwrap();
    register_requested_analysis(
        &mut registry,
        &request.goals,
        &request.analysis_profiles,
        vec![],
        NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: Some(1),
            projection_policy: Default::default(),
        },
        Default::default(),
        None,
    )
    .unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = captures
        .iter()
        .map(|capture| {
            structure_runtime::structure_runtime::native_discovery::native_source_seed(
                &fixture.connection,
                capture,
                &scope,
            )
            .unwrap()
        })
        .collect();
    let owner = fixture.running(&request, "btrfs-goals");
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
        seeds,
        vec![],
    )
    .unwrap();
    assert_eq!(report.failed_activity_count, 0, "{:?}", report.goal_results);
    assert!(report.activity_count > report.activities.len() as u64);
    assert!(report.resident_window.peak_activities <= 16);
    let derived_source =
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&fixture.connection)
            .find_by_case(&fixture.case_id)
            .unwrap()
            .into_iter()
            .find(|source| source.kind == domain::DataSourceKind::BtrfsPool)
            .unwrap();
    let (source, content) =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
            &fixture.connection,
        )
        .current(&fixture.case_id.0, &derived_source.id.0)
        .unwrap();
    let derived = SourceCaptureRef::new(source, content.acquisition_id).unwrap();
    namespace_processing::validate_namespace_for_processing(
        fixture.root.path(),
        &derived.source,
        &fixture.cancel,
    )
    .unwrap();
    let derived_id = canonical_identity("source-capture-v1", &derived).unwrap();
    let physical = captures
        .iter()
        .map(|capture| canonical_identity("source-capture-v1", capture).unwrap())
        .collect::<BTreeSet<_>>();
    let analysis = report
        .goal_results
        .iter()
        .filter(|row| row.goal == StructureGoal::Analyze)
        .collect::<Vec<_>>();
    assert_eq!(analysis.len(), captures.len() + 1);
    let mut expected_consumers = physical.clone();
    expected_consumers.insert(derived_id.clone());
    assert_eq!(
        analysis
            .iter()
            .map(|result| result.consumer_id.clone())
            .collect::<BTreeSet<_>>(),
        expected_consumers
    );
    let derived_analysis = analysis
        .iter()
        .find(|result| result.consumer_id == derived_id)
        .unwrap();
    assert!(!physical.contains(&derived_analysis.consumer_id));
    assert_eq!(
        derived_analysis.profile_id.as_deref(),
        Some("native-import")
    );
    assert_eq!(derived_analysis.status, TargetStatus::Verified);
    assert!(derived_analysis.error.is_none());
    assert!(!derived_analysis.work_keys.is_empty());
    assert!(!derived_analysis.evidence_ids.is_empty());
    for consumer in &physical {
        let member_analysis = analysis
            .iter()
            .find(|result| &result.consumer_id == consumer)
            .unwrap();
        assert_eq!(member_analysis.profile_id.as_deref(), Some("native-import"));
        assert_eq!(member_analysis.status, TargetStatus::NeedsEvidence);
        assert_eq!(
            member_analysis.error,
            Some(StructureGoalFailure::Target {
                failure: domain::structure::TargetFailure::MissingCapabilities {
                    capabilities: BTreeSet::from([domain::structure::CapabilityKind::Namespace]),
                },
            })
        );
        assert!(member_analysis.work_keys.is_empty());
        assert!(member_analysis.evidence_ids.is_empty());
        let inventory = report
            .goal_results
            .iter()
            .find(|result| {
                result.goal == StructureGoal::Inventory && &result.consumer_id == consumer
            })
            .unwrap();
        assert_eq!(inventory.status, TargetStatus::Verified);
        assert!(!inventory.evidence_ids.is_empty());
    }
    assert!(report
        .activities
        .iter()
        .all(|activity| activity.state == domain::structure::ActivityState::Succeeded));
    assert!(!report.goals_complete(), "{:?}", report.goal_results);
    assert!(report.has_verified_goals());
    let persisted = analysis_results::read(
        &fixture.connection,
        fixture.root.path(),
        &owner,
        "native-processing",
    );
    assert!(!persisted.is_empty());
    assert!(persisted
        .iter()
        .all(|result| result.receipt.source_revision == derived.source));
}

#[test]
fn incomplete_full_namespace_analysis_preserves_range_result_and_supports_exact_retry() {
    use persistence_sqlite::repositories::{
        structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
        structure_run_repo::StructureRunRepo,
    };
    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "incomplete-goal",
        domain::DataSourcePlatform::Linux,
        &[
            ("var/log/wtmp", &[0xff; 384]),
            ("home/analyst/.bash_history", b"whoami\n"),
        ],
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::NamespaceQuery, StructureGoal::Analyze]);
    request.analysis_profiles.insert("native-artifacts".into());
    request.targets = vec![full_namespace(&fixture, &capture)];
    let report = execute(&mut fixture, &request, &capture, true);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    let goal = report
        .goal_results
        .iter()
        .find(|row| row.goal == StructureGoal::Analyze)
        .unwrap();
    assert_eq!(goal.status, TargetStatus::Partial);
    assert_eq!(goal.error, Some(StructureGoalFailure::IncompleteOutput));
    let owner = StructureRunRepo::new(&fixture.connection)
        .find_owner_by_activity_run_id(&fixture.case_id.0, &report.run_id)
        .unwrap()
        .unwrap();
    let next = {
        let runs = StructureRunRepo::new(&fixture.connection);
        for target in &report.target_results {
            runs.record_target(&owner, target).unwrap();
        }
        runs.record_goal_results(&owner, &report.goal_completion_metadata().unwrap())
            .unwrap();
        assert_eq!(
            runs.goal_results(&owner.key, &owner.attempt_id)
                .unwrap()
                .len(),
            2
        );
        let scope = RunControlScope::Targets {
            target_ids: BTreeSet::from([goal.consumer_id.clone()]),
        };
        let controls = StructureRunControlRepo::new(&fixture.connection);
        controls.validate_request_scope(&owner, &scope).unwrap();
        runs.transition(
            &owner,
            domain::structure::RunState::Running,
            domain::structure::RunState::Partial,
        )
        .unwrap();
        let next = domain::structure::RunOwner {
            attempt_id: "retry-incomplete-analysis".into(),
            owner_id: "retry-owner".into(),
            ..owner.clone()
        };
        controls
            .retry(
                &owner,
                domain::structure::RunState::Partial,
                &next,
                &scope,
                "retry-incomplete",
            )
            .unwrap();
        runs.transition(
            &next,
            domain::structure::RunState::Queued,
            domain::structure::RunState::Running,
        )
        .unwrap();
        next
    };
    let seed = published_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let retried = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry(&request, true),
            owner: &next,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &fixture.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(retried.failed_activity_count, 0);
    assert!(retried.activity_count > 0);
    assert_eq!(retried.target_results.len(), 1);
    assert_eq!(retried.target_results[0].status, TargetStatus::Verified);
    let analysis = retried
        .goal_results
        .iter()
        .find(|result| result.goal == StructureGoal::Analyze)
        .unwrap();
    assert_eq!(analysis.consumer_id, goal.consumer_id);
    assert_eq!(analysis.status, TargetStatus::Partial);
    assert_eq!(analysis.error, Some(StructureGoalFailure::IncompleteOutput));
    assert!(!analysis.work_keys.is_empty());
    let runs = StructureRunRepo::new(&fixture.connection);
    assert!(analysis.work_keys.iter().all(|key| runs
        .get_activity(&next.key, &next.attempt_id, key)
        .unwrap()
        .is_some()));
}

#[test]
fn goal_support_events_preserve_many_actual_receipts_within_the_existing_event_budget() {
    use domain::structure::{StructureGoalReport, StructureGoalResult, StructureSubmission};
    use persistence_sqlite::repositories::structure_run_repo::{RunPageRequest, StructureRunRepo};
    let mut fixture = raw_fixture::Fixture::new();
    let capture = fixture.source("many-range-receipts", &[0x39; 4096]);
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    let view = canonical_identity("registered-source-view-v1", &capture).unwrap();
    request.targets = (0..32)
        .map(|index| TargetSelector::Block {
            view_id: view.clone(),
            range: ByteRange::new(index * 64, 64).unwrap(),
        })
        .collect();
    request.resource_policy.active_work_items = 128;
    let owner = runs::running(
        &fixture.connection,
        &request,
        "support-events",
        "attempt",
        "owner",
    );
    let registry = registered_registry().unwrap();
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &Arc::default(),
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(report.target_results.len(), 32);
    assert!(report.goals_complete());
    let aggregate = StructureGoalResult {
        consumer_id: StructureSubmission::from_registered(&request)
            .unwrap()
            .identity()
            .unwrap(),
        goal: StructureGoal::RangeRead,
        profile_id: None,
        status: TargetStatus::Verified,
        work_keys: report
            .goal_results
            .iter()
            .flat_map(|result| result.work_keys.iter().cloned())
            .collect(),
        evidence_ids: report
            .goal_results
            .iter()
            .flat_map(|result| result.evidence_ids.iter().cloned())
            .collect(),
        error: None,
    };
    assert!(serde_json::to_vec(&aggregate).unwrap().len() > 4096);
    let expected = StructureGoalReport::new(vec![aggregate]).unwrap();
    let repository = StructureRunRepo::new(&fixture.connection);
    repository.record_goal_results(&owner, &expected).unwrap();
    assert_eq!(
        repository
            .goal_results(&owner.key, &owner.attempt_id)
            .unwrap(),
        expected.results
    );
    let mut cursor = None;
    let mut supports = 0;
    loop {
        let page = repository
            .list_events(
                &owner.key,
                RunPageRequest {
                    limit: 7,
                    cursor,
                    ..Default::default()
                },
            )
            .unwrap();
        for event in page.entries {
            assert!(serde_json::to_vec(&event.event).unwrap().len() <= 4096);
            supports += usize::from(matches!(event.event,
                persistence_sqlite::repositories::structure_run_repo::RunEvent::GoalSupportRecorded { .. }));
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(supports, expected.results[0].work_keys.len());
    assert_eq!(expected.results[0].evidence_ids.len(), 32);
    repository.record_goal_results(&owner, &expected).unwrap();
    let mut conflict = expected;
    conflict.results[0].evidence_ids.pop_first();
    assert!(repository.record_goal_results(&owner, &conflict).is_err());
}

#[test]
fn explicit_analysis_cancellation_keeps_the_other_consumer_and_guards_late_publication() {
    use persistence_sqlite::repositories::{
        structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
        structure_run_repo::StructureRunRepo,
    };
    let mut fixture = Fixture::new();
    let first = support::catalog_with_inputs(
        &mut fixture,
        "cancel-analysis-a",
        domain::DataSourcePlatform::Windows,
        &[("a.txt", b"first actual namespace")],
    );
    let second = support::catalog_with_inputs(
        &mut fixture,
        "cancel-analysis-b",
        domain::DataSourcePlatform::Windows,
        &[("b.txt", b"second actual namespace")],
    );
    let mut request = fixture.request(vec![first.clone(), second.clone()]);
    request.goals = BTreeSet::from([StructureGoal::NamespaceQuery, StructureGoal::Analyze]);
    request.analysis_profiles.insert("native-timeline".into());
    request.targets = vec![
        full_namespace(&fixture, &first),
        full_namespace(&fixture, &second),
    ];
    let cancelled = request.targets[0].identity().unwrap();
    let completed = request.targets[1].identity().unwrap();
    let owner = fixture.running(&request, "analysis-cancel");
    StructureRunControlRepo::new(&fixture.connection)
        .cancel(
            &owner,
            &RunControlScope::Targets {
                target_ids: BTreeSet::from([cancelled.clone()]),
            },
        )
        .unwrap();
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_published_catalog(&mut registry).unwrap();
    register_requested_analysis(
        &mut registry,
        &request.goals,
        &request.analysis_profiles,
        vec![],
        NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: Some(1),
            projection_policy: Default::default(),
        },
        Default::default(),
        None,
    )
    .unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = [first, second.clone()]
        .iter()
        .map(|capture| published_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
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
        seeds,
        vec![],
    )
    .unwrap();
    assert!(report
        .goal_results
        .iter()
        .filter(|row| row.consumer_id == cancelled)
        .all(|row| row.status == TargetStatus::Cancelled));
    assert!(report
        .goal_results
        .iter()
        .filter(|row| row.consumer_id == completed)
        .all(|row| row.status == TargetStatus::Verified));
    assert_eq!(report.analysis_results.len(), 1);
    let analysis = report.analysis_results.values().next().unwrap();
    assert_eq!(analysis.source_revision, second.source);
    let original = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &second.source,
        &analysis.receipt.id,
    )
    .unwrap();
    StructureRunControlRepo::new(&fixture.connection)
        .cancel(
            &owner,
            &RunControlScope::Targets {
                target_ids: BTreeSet::from([completed]),
            },
        )
        .unwrap();
    fixture
        .connection
        .with_immediate_tx(|transaction| -> Result<(), persistence_sqlite::DbError> {
            let mut metadata = report.goal_completion_metadata().unwrap();
            structure_runtime::structure_runtime::goal_requirements::guard_goal_publication(
                transaction,
                &owner,
                &mut metadata,
            )
            .unwrap();
            assert!(metadata
                .results
                .iter()
                .all(|row| row.status == TargetStatus::Cancelled));
            StructureRunRepo::new(transaction)
                .record_goal_results_in_transaction(&owner, &metadata)
                .unwrap();
            Ok(())
        })
        .unwrap();
    let retained = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &second.source,
        &analysis.receipt.id,
    )
    .unwrap();
    assert_eq!(retained.receipt, original.receipt);
    assert_eq!(retained.output, original.output);
}

#[test]
fn native_import_dynamically_binds_actual_control_records_from_a_windows_namespace() {
    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture, "default-control-records", domain::DataSourcePlatform::Windows,
        &[("etc/kubernetes/manifests/kube-apiserver.yaml",
            b"apiVersion: v1\nkind: Pod\nmetadata:\n  name: kube-apiserver\nspec:\n  containers:\n    - name: apiserver\n      image: registry.k8s.io/kube-apiserver:v1.31.0\n")],
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request.analysis_profiles.insert("native-import".into());
    let report = execute(&mut fixture, &request, &capture, true);
    assert!(report.goals_complete(), "{:?}", report.goal_results);
    let metadata = report
        .analysis_results
        .values()
        .find(|result| result.profile_id == "kubernetes-metadata")
        .unwrap();
    let adaptation = report
        .analysis_results
        .values()
        .find(|result| result.profile_id == "layer-analysis-inputs")
        .unwrap();
    assert_eq!(adaptation.source_revision, capture.source);
    let entries: Vec<structure_runtime::structure_runtime::frontier::CapabilityEntry> =
        serde_json::from_value(adaptation.details["entries"].clone()).unwrap();
    assert!(entries
        .iter()
        .any(|entry| entry.capability.kind == domain::structure::CapabilityKind::ResourceRecords));
    assert!(entries.iter().all(
        |entry| entry.capability.integrity == domain::structure::CapabilityIntegrity::Observed
    ));
    assert!(report
        .goal_results
        .iter()
        .find(|result| result.goal == StructureGoal::Analyze)
        .unwrap()
        .evidence_ids
        .contains(&metadata.receipt.id));
    assert!(report
        .analysis_results
        .values()
        .all(|result| result.profile_id != "guest-linux-artifacts"));
    let stored = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &capture.source,
        &adaptation.receipt.id,
    )
    .unwrap();
    assert_eq!(stored.output, adaptation.details);
}

#[test]
fn a_selected_full_namespace_requires_its_actual_control_metadata_analysis() {
    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "selected-control-namespace",
        domain::DataSourcePlatform::Windows,
        &[(
            "etc/kubernetes/manifests/kube-apiserver.yaml",
            b"apiVersion: v1\nkind: Pod\nmetadata:\n  name: kube-apiserver\nspec:\n  containers:\n    - name: apiserver\n      image: registry.k8s.io/kube-apiserver:v1.31.0\n",
        )],
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::NamespaceQuery, StructureGoal::Analyze]);
    request.analysis_profiles.insert("native-import".into());
    request.targets = vec![full_namespace(&fixture, &capture)];
    let selected = request.targets[0].identity().unwrap();
    let report = execute(&mut fixture, &request, &capture, true);
    assert!(report.goals_complete(), "{:?}", report.goal_results);
    assert_eq!(report.target_results.len(), 1);
    assert_eq!(report.target_results[0].target_id, selected);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    let metadata = report
        .analysis_results
        .values()
        .find(|result| result.profile_id == "kubernetes-metadata")
        .unwrap();
    let goal = report
        .goal_results
        .iter()
        .find(|result| result.goal == StructureGoal::Analyze)
        .unwrap();
    assert_eq!(goal.consumer_id, selected);
    assert!(goal.evidence_ids.contains(&metadata.receipt.id));
    assert!(serde_json::to_string(&metadata.details)
        .unwrap()
        .contains("kube-apiserver"));
    let owner = persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
        &fixture.connection,
    )
    .find_owner_by_activity_run_id(&fixture.case_id.0, &report.run_id)
    .unwrap()
    .unwrap();
    persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
        &fixture.connection,
    )
    .record_goal_results(&owner, &report.goal_completion_metadata().unwrap())
    .unwrap();
}

#[test]
fn a_declared_control_profile_without_records_preserves_its_named_capability_gap() {
    let mut fixture = Fixture::new();
    let capture = support::catalog_with_inputs(
        &mut fixture,
        "namespace-without-control-records",
        domain::DataSourcePlatform::Windows,
        &[("notes.txt", b"actual ordinary namespace content")],
    );
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request
        .analysis_profiles
        .insert("kubernetes-metadata".into());
    let report = execute(&mut fixture, &request, &capture, true);
    assert!(!report.goals_complete());
    let goal = report
        .goal_results
        .iter()
        .find(|result| result.goal == StructureGoal::Analyze)
        .unwrap();
    assert_eq!(goal.profile_id.as_deref(), Some("kubernetes-metadata"));
    assert_eq!(goal.status, TargetStatus::NeedsEvidence);
    assert_eq!(
        goal.error,
        Some(StructureGoalFailure::Target {
            failure: domain::structure::TargetFailure::MissingCapabilities {
                capabilities: BTreeSet::from([domain::structure::CapabilityKind::ResourceRecords]),
            },
        })
    );
    assert!(report
        .goal_results
        .iter()
        .any(|result| result.goal == StructureGoal::Inventory
            && result.status == TargetStatus::Verified));
    assert!(report
        .analysis_results
        .values()
        .all(|result| result.profile_id != "kubernetes-metadata"));
}

#[test]
#[ignore = "requires FORENSICS_CEPH_METADATA_INPUT with one actual complete BlueStore RAW/E01 source"]
fn actual_bluestore_metadata_and_an_independent_namespace_complete_their_default_goals() {
    use structure_runtime::structure_runtime::{
        native_catalog::{register_native_catalog, NativeCatalogInput},
        native_discovery::{native_source_seed, register_native_discovery},
    };
    let mut fixture = Fixture::new();
    let path = std::path::PathBuf::from(std::env::var("FORENSICS_CEPH_METADATA_INPUT").unwrap());
    let mut config = import_core::import_precheck::prepare_import_source_config(
        path.to_str().unwrap(),
        domain::DataSourcePlatform::Unknown,
        None,
    )
    .unwrap();
    let kind = match config.kind {
        domain::DataSourceKind::Raw => domain::structure::StructureBootstrapSourceKind::RawFile,
        domain::DataSourceKind::E01 => domain::structure::StructureBootstrapSourceKind::E01File,
        _ => panic!("the explicit fixture must be RAW/E01 BlueStore evidence"),
    };
    let capture = discovery::freeze(&mut fixture, &path, kind);
    config.existing_data_source_id = Some(domain::DataSourceId(capture.source.source_id.clone()));
    let independent = support::catalog_with_inputs(
        &mut fixture,
        "independent-file-namespace",
        domain::DataSourcePlatform::Windows,
        &[("notes.txt", b"an independent actual namespace")],
    );
    let mut request = fixture.request(vec![capture.clone(), independent.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request.analysis_profiles.insert("native-import".into());
    request.resource_policy.active_work_items = 256;
    let scope = source_scope_id(&request).unwrap();
    let seeds = vec![
        native_source_seed(&fixture.connection, &capture, &scope).unwrap(),
        published_source_seed(&fixture.connection, &independent, &scope).unwrap(),
    ];
    let mut registry = ExecutableRegistry::new(64).unwrap();
    register_native_discovery(&mut registry).unwrap();
    register_native_catalog(
        &mut registry,
        vec![NativeCatalogInput {
            capture: capture.clone(),
            import_config: config,
            job_id: fixture.job_id.clone(),
            max_import_workers: Some(1),
        }],
        None,
        None,
    )
    .unwrap();
    register_requested_analysis(
        &mut registry,
        &request.goals,
        &request.analysis_profiles,
        vec![],
        NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: Some(1),
            projection_policy: Default::default(),
        },
        Default::default(),
        None,
    )
    .unwrap();
    let owner = fixture.running(&request, "actual-osd-default-analysis");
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
        seeds,
        vec![],
    )
    .unwrap();
    let osd = report
        .analysis_results
        .values()
        .find(|result| result.profile_id == "ceph-osd-metadata")
        .unwrap();
    assert_eq!(osd.source_revision, capture.source);
    let id = canonical_identity("source-capture-v1", &capture).unwrap();
    let goal = report
        .goal_results
        .iter()
        .find(|result| result.consumer_id == id && result.goal == StructureGoal::Analyze)
        .unwrap();
    assert_eq!(goal.status, TargetStatus::Verified);
    assert!(goal.evidence_ids.contains(&osd.receipt.id));
    assert!(report
        .analysis_results
        .values()
        .filter(|result| result.source_revision == capture.source)
        .all(|result| result.profile_id != "native-processing"));
    let control = persistence_source::control::open_registered_source_db_read_only(
        &fixture.connection,
        fixture.root.path(),
        &domain::DataSourceId(capture.source.source_id),
    )
    .unwrap();
    assert_eq!(
        persistence_source::repositories::file_repo::FileRepo::new(&control)
            .count_all()
            .unwrap(),
        0
    );
    let independent_id = canonical_identity("source-capture-v1", &independent).unwrap();
    assert_eq!(
        report
            .goal_results
            .iter()
            .find(|result| {
                result.consumer_id == independent_id && result.goal == StructureGoal::Analyze
            })
            .unwrap()
            .status,
        TargetStatus::Verified
    );
}
use super::runtime_report_goals_test_ext::RuntimeReportGoalsTestExt;
use super::runtime_report_test_ext::RuntimeReportTestExt;
use crate::tests::namespace_processing;
