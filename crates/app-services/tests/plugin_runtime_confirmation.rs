#![cfg(windows)]

mod plugin_fixture_util;
#[path = "support/plugin_runtime.rs"]
mod plugin_runtime;

#[path = "plugin_runtime_confirmation/empty_generation.rs"]
mod empty_generation;
#[path = "plugin_runtime_confirmation/integrity.rs"]
mod integrity;

use std::{
    collections::BTreeSet,
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use app_services::analysis::{AnalysisError, AnalysisService};
use domain::{
    analysis_query::{
        AnalysisExtractionPhaseDto, AnalysisExtractionProgressDto, AnalysisWorkStageDto,
    },
    structure::{AcquisitionId, RunKey, RunState},
    DataSourcePlatform,
};
use import_core::native_processing_service::{NativeProcessingProgress, NativeProcessingResult};
use persistence_source::repositories::{artifact_repo::ArtifactRepo, file_repo::FileRepo};
use persistence_sqlite::repositories::{
    source_capability_repo::SourceCapabilityRepo,
    source_revision_repo::SourceRevisionRepo,
    structure_receipt_repo::StructureReceiptRepo,
    structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use source_kernel::task_runtime::TaskManager;
use structure_runtime::structure_runtime::RuntimeCapabilityPort;

use plugin_runtime::PluginCase;

#[test]
fn actual_fixture_plugin_is_confirmed_with_partial_coverage_and_request_replay() {
    let fixture = PluginCase::new(&["good"], plugin_fixture_util::stage_plugins);
    let reference = fixture.start("fixture-confirmation");
    let record = fixture.wait(&reference);
    assert!(matches!(
        record.state,
        RunState::Succeeded | RunState::Partial
    ));
    let connection = fixture.active.connection().unwrap();
    let row = SourceCapabilityRepo::new(&connection)
        .get(
            &fixture.active.meta.id.0,
            &fixture.source_id().0,
            "artifacts",
        )
        .unwrap()
        .unwrap();
    assert_eq!(row.state, "partial");
    let receipt_id = row.result_receipt_id.as_deref().unwrap();
    let receipt = StructureReceiptRepo::new(&connection)
        .confirmed_snapshot(&fixture.active.meta.id.0, receipt_id)
        .unwrap()
        .unwrap();
    assert_eq!(receipt.source_revision, fixture.capture.source);
    assert_eq!(receipt.attempt.attempt_id, reference.attempt_id);
    assert!(row.matches_receipt(&receipt));
    let stored = persistence_source::analysis_results::read_analysis_result(
        &fixture.active.case_root,
        &fixture.capture.source,
        receipt_id,
    )
    .unwrap();
    assert_eq!(stored.receipt, receipt);
    let result: NativeProcessingResult = serde_json::from_value(stored.output).unwrap();
    assert_eq!(result.counts.scanned_inputs, 1);
    assert_eq!(result.counts.artifact_records, 1);
    assert_eq!(result.counts.timeline_records, 0);
    assert_eq!(
        result.manifest.selected_categories,
        BTreeSet::from(["PluginArtifacts".into()])
    );
    assert!(result.manifest.covered_categories.is_empty());
    assert_eq!(result.counts.failed_inputs, 1);
    assert_eq!(
        result.manifest.plugin_policy.as_deref(),
        Some(
            fixture
                .capabilities
                .analysis_runtime()
                .plugin_policy_identity(DataSourcePlatform::Windows)
                .as_str()
        )
    );
    assert!(!result.artifacts_complete());
    assert!(result.manifest.baseline.is_none());
    let control = persistence_source::control::open_registered_source_db(
        &connection,
        &fixture.active.case_root,
        &fixture.source_id(),
    )
    .unwrap();
    let entry = FileRepo::new(&control)
        .find_by_data_source(&fixture.source_id())
        .unwrap()
        .into_iter()
        .find(|entry| entry.name == "observed.mfx")
        .unwrap();
    let artifacts = ArtifactRepo::new(&control).list_by_family(None).unwrap();
    assert_eq!(artifacts.len(), 1);
    assert_eq!(artifacts[0].source_object_id.as_ref(), Some(&entry.id));
    assert_eq!(
        artifacts[0].extractor_id.as_deref(),
        Some("meow.fixture.good")
    );
    assert_eq!(artifacts[0].extractor_version.as_deref(), Some("0.1.0"));
    assert_eq!(
        artifacts[0].attrs["inputBytes"],
        serde_json::json!(b"actual fixture plugin input")
    );
    drop(control);
    drop(connection);
    assert_eq!(fixture.tasks.task_count(), 0);
    let replay = fixture.start("fixture-confirmation");
    assert_eq!(replay.run_id, reference.run_id);
    assert_eq!(replay.attempt_id, reference.attempt_id);
    assert_eq!(replay.state, record.state);
    assert_eq!(fixture.tasks.task_count(), 0);
    let replayed = fixture.run(&replay);
    assert_eq!(replayed.state, record.state);
    assert_eq!(replayed.registration, record.registration);
    let connection = fixture.active.connection().unwrap();
    let activities = StructureRunRepo::new(&connection)
        .list_activities(
            record.key(),
            &reference.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap();
    let definition = &activities
        .entries
        .iter()
        .find(|activity| {
            activity
                .registration
                .definition
                .pointer("/work/operationId")
                .and_then(serde_json::Value::as_str)
                == Some("process-plugins")
        })
        .unwrap()
        .registration
        .definition;
    assert_eq!(
        definition["parameters"]["capture"],
        serde_json::to_value(&fixture.capture).unwrap()
    );
    assert_eq!(
        definition["parameters"]["pluginPolicy"],
        serde_json::json!(result.manifest.plugin_policy)
    );
    assert_eq!(
        receipt.policy_version,
        format!(
            "{}:{}",
            import_core::native_processing_service::NativeProcessingKind::Plugins.producer_policy(),
            result.manifest.plugin_policy.unwrap(),
        )
    );
}

#[test]
fn changed_capture_rejects_a_new_plugin_request_without_registering_a_job() {
    let fixture = PluginCase::new(&["good"], plugin_fixture_util::stage_plugins);
    let connection = fixture.active.connection().unwrap();
    let (revision, mut content) = SourceRevisionRepo::new(&connection)
        .current(&fixture.active.meta.id.0, &fixture.source_id().0)
        .unwrap();
    content.acquisition_id = AcquisitionId::new("updated-plugin-capture").unwrap();
    let changed = SourceRevisionRepo::new(&connection)
        .bind(&revision.case_id, &revision.source_id, &content, true)
        .unwrap();
    assert_ne!(changed, revision);
    let jobs_before: u64 = connection
        .query_row("SELECT COUNT(*) FROM jobs", [], |row| row.get(0))
        .unwrap();
    let runs_before: u64 = connection
        .query_row("SELECT COUNT(*) FROM structure_runs", [], |row| row.get(0))
        .unwrap();
    drop(connection);
    assert!(matches!(
        AnalysisService::new().start(
            &fixture.active,
            fixture.request("stale-capture"),
            &fixture.tasks,
            Arc::new(fixture.capabilities.clone()),
        ),
        Err(AnalysisError::Import(_))
    ));
    let connection = fixture.active.connection().unwrap();
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM jobs", [], |row| row.get::<_, u64>(0))
            .unwrap(),
        jobs_before
    );
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM structure_runs", [], |row| row
                .get::<_, u64>(0))
            .unwrap(),
        runs_before
    );
    assert_eq!(fixture.tasks.task_count(), 0);
}

#[test]
fn plugin_increment_inherits_confirmed_result_and_excludes_visible_unconfirmed_records() {
    let mut fixture = PluginCase::new(&["good"], plugin_fixture_util::stage_plugins);
    let first = fixture.start("confirmed-plugin-baseline");
    fixture.wait(&first);
    let (baseline, _) = fixture.confirmed();
    let connection = fixture.active.connection().unwrap();
    let control = persistence_source::control::open_registered_source_db(
        &connection,
        &fixture.active.case_root,
        &fixture.source_id(),
    )
    .unwrap();
    let mut unpublished = ArtifactRepo::new(&control)
        .list_by_family(None)
        .unwrap()
        .remove(0);
    unpublished.id = domain::ArtifactId("unconfirmed-plugin-artifact".into());
    unpublished.title = "Unconfirmed analysis output".into();
    let mut staged = analysis_core::analysis_service::stage_native_records(
        &control,
        &fixture.active.case_root,
        &fixture.source_id().0,
        &[unpublished],
        &[],
    )
    .unwrap();
    let transaction =
        rusqlite::Transaction::new_unchecked(&control, rusqlite::TransactionBehavior::Immediate)
            .unwrap();
    let publication = staged.bind(&transaction).unwrap();
    transaction.commit().unwrap();
    drop(publication);
    staged.commit();
    assert_eq!(
        ArtifactRepo::new(&control)
            .list_by_family(None)
            .unwrap()
            .len(),
        2
    );
    drop(control);
    drop(connection);
    let plugins = plugin_fixture_util::stage_plugins(&["good", "action"]);
    let report = analysis_plugins::plugin_loader::load_plugins_from_dirs_reporting(&[plugins
        .path()
        .to_owned()]);
    assert_eq!(report.plugins.len(), 2);
    fixture.capabilities = fixture.capabilities.with_plugins(report);
    let increment = fixture.start("plugin-confirmed-increment");
    fixture.wait(&increment);
    let (stored, result) = fixture.confirmed();
    assert_ne!(stored.reference.receipt_id, baseline.reference.receipt_id);
    assert_eq!(
        stored.receipt.source_revision,
        baseline.receipt.source_revision
    );
    assert_eq!(result.manifest.baseline.as_ref(), Some(&baseline.reference));
    assert_eq!(result.counts.artifact_records, 1);
    assert_eq!(result.details["plugins"].as_array().unwrap().len(), 2);
    let connection = fixture.active.connection().unwrap();
    let lineage = persistence_sqlite::repositories::evidence_lineage_repo::EvidenceLineageRepo::new(
        &connection,
    );
    let prior_assertion = lineage
        .analysis_output_assertion(&baseline.receipt)
        .unwrap()
        .unwrap();
    let output_assertion = lineage
        .analysis_output_assertion(&stored.receipt)
        .unwrap()
        .unwrap();
    let assertion = lineage
        .version(
            &fixture.active.meta.id.0,
            output_assertion.assertion_identity().unwrap().version_id(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        assertion.version.definition().fixed_inputs,
        vec![prior_assertion]
    );
    assert_eq!(
        assertion.relation,
        domain::evidence_lineage::LineageRelationKind::ContentDependency
    );
    assert!(assertion
        .version
        .definition()
        .fixed_inputs
        .iter()
        .all(|input| { input.kind() == domain::evidence_lineage::EvidenceKind::Assertion }));
    let control = persistence_source::control::open_registered_source_db(
        &connection,
        &fixture.active.case_root,
        &fixture.source_id(),
    )
    .unwrap();
    let artifacts = ArtifactRepo::new(&control).list_by_family(None).unwrap();
    assert_eq!(artifacts.len(), 1);
    assert_eq!(artifacts[0].title, "fixture artifact");
}

#[test]
fn empty_plugin_run_reuses_confirmed_generation_with_a_new_run_and_receipt() {
    let mut fixture = PluginCase::new(&["good"], plugin_fixture_util::stage_plugins);
    let first = fixture.start("confirmed-before-empty");
    fixture.wait(&first);
    let (baseline, prior) = fixture.confirmed();
    fixture.capabilities = fixture
        .capabilities
        .with_plugins(analysis_plugins::plugin_loader::PluginLoadReport::default());
    let empty = fixture.start("empty-plugin-run");
    fixture.wait(&empty);
    let (stored, result) = fixture.confirmed();
    assert_ne!(empty.run_id, first.run_id);
    assert_ne!(empty.attempt_id, first.attempt_id);
    assert_ne!(stored.reference.receipt_id, baseline.reference.receipt_id);
    assert_eq!(result.manifest.generation, prior.manifest.generation);
    assert_eq!(
        result.manifest.artifact_revision,
        prior.manifest.artifact_revision
    );
    assert_eq!(
        result.manifest.timeline_revision,
        prior.manifest.timeline_revision
    );
    assert_eq!(result.manifest.baseline.as_ref(), Some(&baseline.reference));
    assert_eq!(result.counts.scanned_inputs, 0);
    assert_eq!(
        result.counts.artifact_records,
        prior.counts.artifact_records
    );
}

struct CancelDiscovery {
    database: PathBuf,
    tasks: Arc<TaskManager>,
    observed: AtomicBool,
    publication: bool,
}

impl NativeProcessingProgress for CancelDiscovery {
    fn run_changed(&self, _: &domain::structure_query::RunSignal) {}

    fn analysis(&self, progress: AnalysisExtractionProgressDto) {
        let requested = if self.publication {
            progress.work.as_ref().is_some_and(|work| {
                work.stage == AnalysisWorkStageDto::Publication && work.complete
            })
        } else {
            progress.phase == AnalysisExtractionPhaseDto::Discovering
        };
        if !requested || self.observed.swap(true, Ordering::AcqRel) {
            return;
        }
        let connection = persistence_sqlite::open_existing(&self.database).unwrap();
        let record = StructureRunRepo::new(&connection)
            .get(&RunKey {
                case_id: progress.case_id,
                run_id: progress.run_id,
            })
            .unwrap()
            .unwrap();
        StructureRunControlRepo::new(&connection)
            .cancel(&record.registration.owner, &RunControlScope::Run)
            .unwrap();
        self.tasks
            .cancel(record.registration.job_id.as_deref().unwrap());
    }

    fn timeline(&self, _: &str, _: &str, _: domain::import::TimelineWork, _: u64, _: Option<u64>) {}
}

#[test]
fn cancellation_during_plugin_discovery_has_no_confirmed_artifact_output() {
    let mut fixture = PluginCase::new(&["good"], plugin_fixture_util::stage_plugins);
    let cancel = Arc::new(CancelDiscovery {
        database: fixture.active.db_path(),
        tasks: Arc::clone(&fixture.tasks),
        observed: AtomicBool::new(false),
        publication: false,
    });
    fixture.capabilities = fixture
        .capabilities
        .with_processing_progress(cancel.clone());
    let reference = fixture.start("cancel-at-discovery");
    let record = fixture.wait(&reference);
    assert!(cancel.observed.load(Ordering::Acquire));
    assert_eq!(record.state, RunState::Cancelled);
    assert_no_confirmed_plugin_output(&fixture, &reference);
}

#[test]
fn cancellation_after_generation_binding_preserves_the_confirmed_receipt() {
    let mut fixture = PluginCase::new(&["good"], plugin_fixture_util::stage_plugins);
    let first = fixture.start("baseline-before-publication-cancel");
    fixture.wait(&first);
    let (baseline, prior) = fixture.confirmed();
    let cancel = Arc::new(CancelDiscovery {
        database: fixture.active.db_path(),
        tasks: Arc::clone(&fixture.tasks),
        observed: AtomicBool::new(false),
        publication: true,
    });
    let plugins = plugin_fixture_util::stage_plugins(&["good", "action"]);
    let report = analysis_plugins::plugin_loader::load_plugins_from_dirs_reporting(&[plugins
        .path()
        .to_owned()]);
    assert_eq!(report.plugins.len(), 2);
    fixture.capabilities = fixture
        .capabilities
        .with_plugins(report)
        .with_processing_progress(cancel.clone());
    let reference = fixture.start("cancel-after-generation-bind");
    let record = fixture.wait(&reference);
    assert!(cancel.observed.load(Ordering::Acquire));
    assert_eq!(record.state, RunState::Cancelled);
    let (stored, _) = fixture.confirmed();
    assert_eq!(stored.reference, baseline.reference);
    let connection = fixture.active.connection().unwrap();
    let control = persistence_source::control::open_registered_source_db(
        &connection,
        &fixture.active.case_root,
        &fixture.source_id(),
    )
    .unwrap();
    assert_ne!(
        persistence_source::control::generation::generation_name(&control).unwrap(),
        prior.manifest.generation
    );
    let activities = StructureRunRepo::new(&connection)
        .list_activities(
            record.key(),
            &reference.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap();
    assert_unconfirmed_plugin_activity(&activities.entries);
}

#[test]
fn actual_plugin_read_failure_has_no_confirmed_artifact_output() {
    let fixture = PluginCase::new(&["good"], plugin_fixture_util::stage_plugins);
    let _lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&fixture.evidence)
        .unwrap();
    let reference = fixture.start("locked-plugin-input");
    let record = fixture.wait(&reference);
    assert!(matches!(record.state, RunState::Failed | RunState::Partial));
    assert_no_confirmed_plugin_output(&fixture, &reference);
}

fn assert_no_confirmed_plugin_output(
    fixture: &PluginCase,
    reference: &domain::structure::RunReference,
) {
    let connection = fixture.active.connection().unwrap();
    let row = SourceCapabilityRepo::new(&connection)
        .get(
            &fixture.active.meta.id.0,
            &fixture.source_id().0,
            "artifacts",
        )
        .unwrap();
    assert!(row.is_none_or(|row| row.result_receipt_id.is_none()));
    let activities = StructureRunRepo::new(&connection)
        .list_activities(
            &RunKey {
                case_id: reference.case_id.clone(),
                run_id: reference.run_id.clone(),
            },
            &reference.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap();
    assert!(activities.next_cursor.is_none());
    assert_unconfirmed_plugin_activity(&activities.entries);
}

fn assert_unconfirmed_plugin_activity(
    activities: &[persistence_sqlite::repositories::structure_run_repo::RunActivity],
) {
    let plugin = activities
        .iter()
        .filter(|activity| {
            activity
                .registration
                .definition
                .pointer("/work/operationId")
                .and_then(serde_json::Value::as_str)
                == Some("process-plugins")
        })
        .collect::<Vec<_>>();
    assert!(!plugin.is_empty());
    assert!(plugin
        .iter()
        .all(|activity| { activity.registration.activity.output_receipt.is_none() }));
}
