use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{
    canonical_identity, NamespaceFilter, StructureGoal, StructureSubmission, TargetSelector,
};
use import_core::import_analysis::ImportAnalysisMode;
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;

use super::super::super::{
    archived, completion::GoalContext, default_metadata, validate_analysis_profiles,
};
use super::{ReportIdentity, RequestIdentity};
use crate::{
    structure_runtime::{
        frontier::CapabilityIndex,
        goal_requirements::register_requested_analysis,
        native_catalog::{published_source_seed, register_published_catalog},
        native_processing::NativeProcessingSettings,
        run, source_scope_id,
        target_control::{DemandPlan, TargetConsumers},
        ActivityDag, ActivityDefinition, ExecutableRegistry, RuntimeStart,
    },
    tests::catalog_fixture::Fixture,
};

#[test]
fn current_native_namespace_witness_does_not_credit_another_source() {
    assert_current_native_namespace_witness(false);
}

#[test]
fn current_native_namespace_witness_does_not_credit_filtered_namespace() {
    assert_current_native_namespace_witness(true);
}

fn assert_current_native_namespace_witness(explicit: bool) {
    let mut fixture = Fixture::new();
    let first = fixture.observed_directory_with_files(
        "namespace-witness-first",
        &[("home/analyst/.bash_history", b"whoami\n")],
    );
    let second = fixture.observed_directory("namespace-witness-other");
    let first_target = full_namespace(&fixture, &first.capture);
    let second_target = full_namespace(&fixture, &second.capture);
    let mut request = fixture.request(vec![first.capture.clone(), second.capture.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request.analysis_profiles.insert("native-search".into());
    let mut registry = ExecutableRegistry::new(32).unwrap();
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
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| published_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let owner = fixture.running(&request, "current-native-namespace-witness");
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let mut report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            submission: &submission,
            registry: &registry,
            owner: &owner,
            cancel: &fixture.cancel,
        },
        seeds,
        vec![],
    )
    .unwrap();
    let key = report
        .analysis_results
        .iter()
        .find(|(_, result)| {
            result.profile_id == "native-processing"
                && result.source_revision == first.capture.source
        })
        .unwrap()
        .0
        .clone();
    let stored = StructureRunRepo::new(&fixture.connection)
        .get_activity(&owner.key, &owner.attempt_id, &key)
        .unwrap()
        .unwrap();
    assert!(report.activities.contains(&stored.registration.activity));
    let definition: ActivityDefinition =
        serde_json::from_value(stored.registration.definition).unwrap();
    assert_eq!(definition.work.operation_id, "process-search");
    let mut dag = ActivityDag::new(4, 16).unwrap();
    dag.insert_with_completed(vec![definition], &BTreeSet::new())
        .unwrap();
    // Project the real report to one retirement window. No resident capabilities
    // or prior goal archive may independently supply the namespace witness.
    report
        .activities
        .retain(|activity| activity.work_key == key);
    report.goal_results.clear();
    let capabilities = CapabilityIndex::with_limits(4, 32).unwrap();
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
    let expected = if explicit {
        let mut filtered = first_target.clone();
        let TargetSelector::Namespace { query, .. } = &mut filtered else {
            panic!("actual namespace target");
        };
        query.filters.insert(NamespaceFilter::EntryKind {
            native_kind: "file".into(),
        });
        request.targets = vec![first_target, second_target, filtered];
        request
            .targets
            .iter()
            .enumerate()
            .map(|(index, target)| (target.identity().unwrap(), index == 0))
            .collect::<Vec<_>>()
    } else {
        vec![
            (
                canonical_identity("source-capture-v1", &first.capture).unwrap(),
                true,
            ),
            (
                canonical_identity("source-capture-v1", &second.capture).unwrap(),
                false,
            ),
        ]
    };
    request.validate().unwrap();
    let consumers = expected.iter().map(|(id, _)| id.clone()).collect();
    let plan = DemandPlan {
        active_targets: consumers,
        ..Default::default()
    };
    let bindings = TargetConsumers::new(&request).unwrap();
    let request_identity = RequestIdentity::new(&request).unwrap();
    let identity = ReportIdentity::new(
        &request_identity,
        &dag,
        &plan,
        &report,
        &plan.active_targets,
    )
    .unwrap();
    let selected_submission = StructureSubmission::from_registered(&request).unwrap();
    let start = RuntimeStart {
        connection: &mut fixture.connection,
        case_root: fixture.root.path(),
        request: &request,
        submission: &selected_submission,
        registry: &registry,
        owner: &owner,
        cancel: &fixture.cancel,
    };
    let context = GoalContext {
        start: &start,
        finalizing: false,
        profiles: validate_analysis_profiles(&request.goals, &request.analysis_profiles).unwrap(),
        request: &request,
        registry: &registry,
        dag: &dag,
        capabilities: &capabilities,
        plan: &plan,
        report: &report,
        request_consumer_id: selected_submission.identity().unwrap(),
        captures: &captures,
        identity,
        bindings: &bindings,
    };
    for (consumer, expected) in expected {
        assert_eq!(
            archived::namespace(&context, &consumer).unwrap().is_some(),
            expected,
            "current native namespace witness for {consumer}"
        );
        assert_eq!(
            default_metadata::has_namespace(&context, &consumer).unwrap(),
            expected,
            "native namespace applicability for {consumer}"
        );
    }
}

fn full_namespace(
    fixture: &Fixture,
    capture: &domain::structure::SourceCaptureRef,
) -> TargetSelector {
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
