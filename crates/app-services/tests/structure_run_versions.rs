#[path = "../../structure-runtime/tests/support/structure_case_fixture.rs"]
mod case;
#[path = "support/unified_import_fixture.rs"]
mod unified_import;

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::import::StructureRunCapabilityPort;
use domain::structure_query::{
    ActivityPlan, RunPage, RunPageRequest, RunRequest, RunSummary, StructureActivity,
    StructureTarget,
};
use domain::{
    structure::{
        EvidenceRequirement, RunOwner, RunState, SourceCaptureRef, StructureGoal,
        StructureGoalFailure, StructureInputRef, StructureSubmission, TargetCoverage,
        TargetFailure, TargetSelector, TargetStatus, VersionBoundary, VersionSelection,
    },
    DataSourcePlatform,
};
use import_core::catalog::published_catalog_result;
use import_core::catalog::CatalogBuildResult;
use import_core::pipeline::prepare_import_source_config_with_kind;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_db::ActiveCase;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::runs::StructureRunQueryService;
use structure_runtime::structure_runtime::catalog_namespace_target;

struct Fixture {
    case: case::Fixture,
    catalog: CatalogBuildResult,
    boundary: VersionBoundary,
    target: TargetSelector,
    policy: domain::structure::StructureResourcePolicy,
}

impl Fixture {
    fn new() -> Self {
        let mut case = case::Fixture::new();
        let directory = case.root.path().join("historical-namespace");
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(
            directory.join("first.txt"),
            b"first published namespace file",
        )
        .unwrap();
        std::fs::write(
            directory.join("second.txt"),
            b"second published namespace file",
        )
        .unwrap();
        let config = prepare_import_source_config_with_kind(
            directory.to_str().unwrap(),
            DataSourcePlatform::Linux,
            None,
            None,
        )
        .unwrap();
        let job = JobRepo::new(&case.connection)
            .create(&case.case_id.0, "Publish versioned directory")
            .unwrap();
        let imported = unified_import::execute_terminal(
            &mut case.connection,
            &case.case_id,
            case.root.path(),
            config,
            &job,
            unified_import::ImportSettings {
                cancel: &Arc::new(AtomicBool::new(false)),
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
                analysis_mode: ImportAnalysisMode::MetadataOnly,
                capabilities: &StructureRunCapabilityPort::ordinary(),
            },
        )
        .unwrap();
        assert_eq!(imported.state, RunState::Succeeded);
        let imported_run = StructureRunRepo::new(&case.connection)
            .get(&imported.owner.key)
            .unwrap()
            .unwrap();
        let submission: StructureSubmission =
            serde_json::from_value(imported_run.registration.request.payload).unwrap();
        let sources = DataSourceRepo::new(&case.connection)
            .find_by_case(&case.case_id)
            .unwrap();
        assert_eq!(sources.len(), 1);
        let (source, content) = SourceRevisionRepo::new(&case.connection)
            .current(&case.case_id.0, &sources[0].id.0)
            .unwrap();
        let capture = SourceCaptureRef::new(source, content.acquisition_id).unwrap();
        let catalog = published_catalog_result(
            &case.connection,
            case.root.path(),
            &capture,
            &AtomicBool::new(false),
        )
        .unwrap();
        let (_, targets, _) = query(&case, &imported.owner);
        let coverage = targets
            .entries
            .iter()
            .find_map(|entry| match &entry.result.coverage {
                TargetCoverage::Namespace(coverage) => Some(coverage.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            coverage.context.version.native_value,
            catalog.namespace.as_ref().unwrap().snapshot_id
        );
        assert_eq!(
            coverage.context.version.witness_sha256,
            catalog.publication.manifest.immutable_data_digest
        );
        let target = catalog_namespace_target(&catalog).unwrap().unwrap();
        Self {
            case,
            catalog,
            boundary: coverage.context.version,
            target,
            policy: submission.resource_policy,
        }
    }

    fn execute(
        &mut self,
        key: &str,
        boundary: VersionBoundary,
        goals: BTreeSet<StructureGoal>,
    ) -> (RunOwner, RunState) {
        let submission = StructureSubmission {
            case_id: self.case.case_id.0.clone(),
            inputs: vec![StructureInputRef::Registered {
                capture: self.catalog.capture.clone(),
            }],
            targets: vec![self.target.clone()],
            version_selection: VersionSelection::Historical { boundary },
            goals,
            analysis_profiles: BTreeSet::new(),
            resource_policy: self.policy.clone(),
            adapter_hints: BTreeSet::new(),
            import_options: None,
        };
        let created = submit_structure_run(
            &self.case.connection,
            &self.case.case_id,
            &submission,
            key,
            None,
        )
        .unwrap();
        assert!(created.created);
        let owner = created.run.registration.owner;
        let state = execute_structure_run(StructureRunExecution {
            connection: &mut self.case.connection,
            case_root: self.case.root.path(),
            active_case_id: &self.case.case_id,
            owner: &owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap();
        (owner, state)
    }
}

fn query(
    case: &case::Fixture,
    owner: &RunOwner,
) -> (
    RunSummary,
    RunPage<StructureTarget>,
    RunPage<StructureActivity>,
) {
    let active = ActiveCase::new(
        CaseRepo::new(&case.connection)
            .find_by_id(&case.case_id)
            .unwrap()
            .unwrap(),
        case.root.path().to_owned(),
        persistence_sqlite::CaseWriteSession::open_existing(&case.root.path().join("app.db"))
            .unwrap(),
    );
    let service = StructureRunQueryService::new();
    let summary = service
        .get_run(
            &active,
            &RunRequest {
                case_id: owner.key.case_id.clone(),
                run_id: owner.key.run_id.clone(),
            },
        )
        .unwrap();
    let page = RunPageRequest {
        case_id: owner.key.case_id.clone(),
        run_id: owner.key.run_id.clone(),
        cursor: None,
        limit: 128,
        page_bytes: 4 * 1024 * 1024,
    };
    let targets = service
        .list_targets(&active, &page, transport::structure_runs::target_sizing())
        .unwrap();
    let activities = service
        .list_activities(&active, &page, transport::structure_runs::activity_sizing())
        .unwrap();
    assert!(targets.next_cursor.is_none());
    assert!(activities.next_cursor.is_none());
    (summary, targets, activities)
}

#[test]
fn historical_namespace_reads_the_original_published_boundary_after_import_analysis() {
    let mut fixture = Fixture::new();
    let (owner, state) = fixture.execute(
        "historical-match",
        fixture.boundary.clone(),
        BTreeSet::from([StructureGoal::NamespaceQuery]),
    );
    assert_eq!(state, RunState::Succeeded);
    let (summary, targets, activities) = query(&fixture.case, &owner);
    assert_eq!(summary.reference.state, RunState::Succeeded);
    assert_eq!(targets.entries.len(), 1);
    let target = &targets.entries[0];
    let result = target.result.clone();
    assert_eq!(result.target_id, fixture.target.identity().unwrap());
    assert_eq!(result.status, TargetStatus::Verified);
    assert!(!result.evidence_ids.is_empty());
    let TargetCoverage::Namespace(coverage) = result.coverage else {
        panic!("published namespace coverage");
    };
    assert_eq!(coverage.context.version, fixture.boundary);
    assert_eq!(
        coverage.verified_objects().unwrap(),
        fixture.catalog.counts.files + fixture.catalog.counts.directories
    );
    let operations = operations(&activities);
    assert_eq!(
        operations,
        BTreeSet::from([
            "query-published-namespace-catalog".to_owned(),
            "traverse-native-namespace".to_owned(),
        ])
    );
    let current = published_catalog_result(
        &fixture.case.connection,
        fixture.case.root.path(),
        &fixture.catalog.capture,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(current, fixture.catalog);
}

#[test]
fn historical_namespace_rejects_tampered_boundaries_and_keeps_unsupported_goals() {
    let mut fixture = Fixture::new();
    for (index, field) in ["adapter", "kind", "value", "witness"]
        .into_iter()
        .enumerate()
    {
        let mut boundary = fixture.boundary.clone();
        match field {
            "adapter" => boundary.adapter_id.push_str("-changed"),
            "kind" => boundary.native_kind.push_str("-changed"),
            "value" => boundary.native_value.push_str("-changed"),
            "witness" => {
                boundary.witness_sha256 = if boundary.witness_sha256.starts_with('0') {
                    "1"
                } else {
                    "0"
                }
                .repeat(64)
            }
            _ => unreachable!(),
        }
        let (owner, state) = fixture.execute(
            &format!("historical-mismatch-{index}"),
            boundary,
            BTreeSet::from([StructureGoal::NamespaceQuery]),
        );
        assert_eq!(state, RunState::Failed);
        let (summary, targets, activities) = query(&fixture.case, &owner);
        assert_eq!(summary.reference.state, RunState::Failed);
        assert_eq!(targets.entries.len(), 1);
        let result = &targets.entries[0].result;
        assert_eq!(result.target_id, fixture.target.identity().unwrap());
        assert_eq!(result.status, TargetStatus::NeedsEvidence);
        assert_eq!(
            result.error,
            Some(TargetFailure::MissingEvidence {
                requirement: EvidenceRequirement::NativeVersionWitness,
            })
        );
        assert!(result.evidence_ids.is_empty());
        assert_eq!(
            operations(&activities),
            BTreeSet::from(["query-published-namespace-catalog".to_owned()])
        );
    }
    let (owner, state) = fixture.execute(
        "historical-goal",
        fixture.boundary.clone(),
        BTreeSet::from([
            StructureGoal::NamespaceQuery,
            StructureGoal::HistoricalQuery,
        ]),
    );
    assert_eq!(state, RunState::Partial);
    let goals = StructureRunRepo::new(&fixture.case.connection)
        .goal_results(&owner.key, &owner.attempt_id)
        .unwrap();
    let historical = goals
        .iter()
        .find(|goal| goal.goal == StructureGoal::HistoricalQuery)
        .unwrap();
    assert_eq!(historical.status, TargetStatus::UnsupportedFeature);
    assert_eq!(
        historical.error,
        Some(StructureGoalFailure::UnsupportedGoal)
    );
}

fn operations(page: &RunPage<StructureActivity>) -> BTreeSet<String> {
    page.entries
        .iter()
        .map(|activity| match &activity.plan {
            ActivityPlan::Standard(plan) => plan.work.operation_id.clone(),
            ActivityPlan::Bootstrap(plan) => plan.work.operation_id.clone(),
        })
        .collect()
}
