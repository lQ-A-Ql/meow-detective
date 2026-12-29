use app_services::analysis::get_timeline_projection_status;
use app_services::cases as capability_service;
use app_services::cases as case_service;
use app_services::import as post_import_service;
use domain::capability::{
    CapabilityKind as CapabilityKindDto, CapabilityState as CapabilityStateDto,
};
use domain::timeline::query::TimelineProjectionState;
use domain::{
    structure::{ActivityState, RunState},
    DataSourceId, DataSourcePlatform,
};
use import_core::pipeline::ApplicationEvent;
use import_core::processing::ImportAnalysisMode;
use persistence_source::analysis_results::{
    read_analysis_result_with_scope, AnalysisResultRef, AnalysisResultScope,
};
use persistence_source::control as source_db;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::task_runtime::{TaskManager, TaskPriority, TaskScope};
use std::collections::BTreeSet;
use std::sync::{atomic::AtomicBool, mpsc, Arc, Mutex};
use std::time::Duration;
use structure_runtime::runs::NativeProcessingKind;
use structure_runtime::runs::NativeProcessingResult;

#[path = "support/unified_import_fixture.rs"]
mod unified_import_fixture;

#[path = "post_import_lifecycle/scheduling.rs"]
mod scheduling;

#[path = "post_import_lifecycle/timeline_state.rs"]
mod timeline_state;

struct ImportedCase {
    case: source_kernel::source_db::ActiveCase,
    source: DataSourceId,
    outcome: unified_import_fixture::ImportOutcome,
    _root: tempfile::TempDir,
}

#[derive(Default)]
struct ProgressEvents(Mutex<Vec<ApplicationEvent>>);

impl post_import_service::ApplicationEventSink for ProgressEvents {
    fn emit(&self, event: &ApplicationEvent) -> std::io::Result<()> {
        self.0.lock().unwrap().push(event.clone());
        Ok(())
    }
}

fn import_directory() -> ImportedCase {
    let fixture = import_directory_with_entries(
        DataSourcePlatform::Windows,
        &[("document.txt", "investigation text\n")],
    );
    assert_eq!(fixture.outcome.state, RunState::Succeeded);
    fixture
}

fn import_directory_with_entries(
    platform: DataSourcePlatform,
    entries: &[(&str, &str)],
) -> ImportedCase {
    let root = tempfile::tempdir().unwrap();
    let evidence = root.path().join("evidence");
    std::fs::create_dir_all(&evidence).unwrap();
    for (relative, contents) in entries {
        let path = evidence.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
    let case = case_service::create_case(root.path(), "capability lifecycle", None).unwrap();
    let (source, outcome) = case
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            let config = import_core::pipeline::prepare_import_source_config_from_path(
                &evidence.to_string_lossy(),
                platform,
            )
            .unwrap();
            let job = JobRepo::new(conn).create(&case.meta.id.0, "directory import")?;
            let outcome = unified_import_fixture::execute_terminal(
                conn,
                &case.meta.id,
                &case.case_root,
                config,
                &job,
                unified_import_fixture::ImportSettings {
                    max_import_workers: Some(1),
                    max_analysis_workers: Some(1),
                    analysis_mode: ImportAnalysisMode::MetadataOnly,
                    cancel: &Arc::new(AtomicBool::new(false)),
                    capabilities: &app_services::import::StructureRunCapabilityPort::ordinary(),
                },
            )
            .unwrap();
            let source = DataSourceRepo::new(conn)
                .find_by_case(&case.meta.id)?
                .remove(0)
                .id;
            Ok((source, outcome))
        })
        .unwrap();
    ImportedCase {
        _root: root,
        case,
        source,
        outcome,
    }
}

fn runtime() -> post_import_service::PostImportRuntime {
    post_import_service::PostImportRuntime::new(
        Arc::new(TaskManager::new()),
        Arc::new(app_services::import::StructureRunCapabilityPort::ordinary()),
        None,
    )
}

fn state(fixture: &ImportedCase, kind: CapabilityKindDto) -> CapabilityStateDto {
    let conn = fixture.case.write_session().unwrap();
    capability_service::derive_capability_matrix(
        &*conn,
        &fixture.case.case_root,
        &fixture.case.meta.id,
    )
    .unwrap()
    .sources
    .into_iter()
    .find(|row| row.capability == kind && row.data_source_id == fixture.source.0)
    .unwrap()
    .state
}

fn processing_run(
    fixture: &ImportedCase,
    kind: post_import_service::ExecutableCapability,
) -> RunRecord {
    let conn = fixture.case.write_session().unwrap();
    let profile = match kind {
        post_import_service::ExecutableCapability::Artifacts => "native-artifacts",
        post_import_service::ExecutableCapability::Timeline => "native-timeline",
        post_import_service::ExecutableCapability::Search => "native-search",
    };
    StructureRunRepo::new(&*conn)
        .find_processing_run(&fixture.case.meta.id.0, &fixture.source.0, profile, false)
        .unwrap()
        .unwrap()
}

fn prepare_processing(
    fixture: &ImportedCase,
    selection: structure_runtime::intake::NativeProcessingSelection,
) -> RunRecord {
    use structure_runtime::intake::submit_structure_processing;
    use structure_runtime::intake::StructureProcessingRequest;
    let mut conn = fixture.case.write_session().unwrap();
    let job = JobRepo::new(&*conn)
        .create(&fixture.case.meta.id.0, "Source processing")
        .unwrap();
    let (revision, content) = persistence_sqlite::repositories::SourceRevisionRepo::new(&*conn)
        .current(&fixture.case.meta.id.0, &fixture.source.0)
        .unwrap();
    let capture =
        domain::structure::SourceCaptureRef::new(revision, content.acquisition_id).unwrap();
    submit_structure_processing(StructureProcessingRequest {
        connection: &mut *conn,
        case_root: &fixture.case.case_root,
        capture: &capture,
        job_id: &job,
        request_key: &format!("test-processing:{}", uuid::Uuid::new_v4()),
        selection,
        max_analysis_workers: Some(1),
    })
    .unwrap()
    .run
}

#[test]
fn plugin_attempt_is_visible_without_replacing_the_published_artifact_state() {
    let fixture = import_directory();
    let before = state(&fixture, CapabilityKindDto::Artifacts);
    let plugin = prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Plugins,
    );
    let connection = fixture.case.write_session().unwrap();
    let repository = StructureRunRepo::new(&*connection);
    assert!(!repository.is_source_processing_run(plugin.key()).unwrap());
    assert!(repository
        .find_processing_run(
            &fixture.case.meta.id.0,
            &fixture.source.0,
            "native-artifacts",
            true
        )
        .unwrap()
        .is_none());
    let row = capability_service::derive_capability_matrix(
        &*connection,
        &fixture.case.case_root,
        &fixture.case.meta.id,
    )
    .unwrap()
    .sources
    .into_iter()
    .find(|row| row.capability == CapabilityKindDto::Artifacts)
    .unwrap();
    assert_eq!(row.state, before);
    let attempt = row.active_attempt.unwrap();
    assert_eq!(attempt.run_id, plugin.key().run_id);
    assert_eq!(attempt.attempt_id, plugin.registration.owner.attempt_id);
    assert_eq!(attempt.state, CapabilityStateDto::Queued);
}

fn persisted_timeline_result(fixture: &ImportedCase, run: &RunRecord) -> NativeProcessingResult {
    let conn = fixture.case.write_session().unwrap();
    let owner = &run.registration.owner;
    let activities = StructureRunRepo::new(&*conn)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    for row in activities.entries {
        if row
            .registration
            .definition
            .pointer("/work/adapterId")
            .and_then(serde_json::Value::as_str)
            != Some("native-processing")
        {
            continue;
        }
        let Some(receipt_id) = row.registration.activity.output_receipt.as_deref() else {
            continue;
        };
        let checkpoint = StructureRunRepo::new(&*conn)
            .get_checkpoint(
                &owner.key,
                &owner.attempt_id,
                &row.registration.activity.work_key,
                receipt_id,
            )
            .unwrap()
            .unwrap();
        let StoredStructureReceipt::Snapshot(receipt) = StructureReceiptRepo::new(&*conn)
            .get_for_run(owner, receipt_id)
            .unwrap()
            .unwrap()
        else {
            panic!("native processing must retain its snapshot receipt");
        };
        let scope: AnalysisResultScope =
            serde_json::from_value(checkpoint.payload["scope"].clone()).unwrap();
        let reference: AnalysisResultRef =
            serde_json::from_value(checkpoint.payload["reference"].clone()).unwrap();
        let stored = read_analysis_result_with_scope(
            &fixture.case.case_root,
            &receipt.source_revision,
            receipt_id,
            scope,
        )
        .unwrap();
        assert_eq!(stored.receipt, receipt);
        assert_eq!(stored.reference, reference);
        let result: NativeProcessingResult = serde_json::from_value(stored.output).unwrap();
        assert_eq!(result.source_revision, receipt.source_revision);
        if result.kind == NativeProcessingKind::Timeline {
            return result;
        }
    }
    panic!("timeline retry did not persist a native-processing result");
}

#[test]
fn unified_import_completes_catalog_and_all_requested_processing() {
    let fixture = import_directory();
    assert_eq!(fixture.outcome.job.status, "completed");
    assert!(!fixture.outcome.job.partial);
    assert_eq!(fixture.outcome.job.failed_count, 0);
    let conn = fixture.case.write_session().unwrap();
    let matrix = capability_service::derive_capability_matrix(
        &*conn,
        &fixture.case.case_root,
        &fixture.case.meta.id,
    )
    .unwrap();
    for kind in [
        CapabilityKindDto::Catalog,
        CapabilityKindDto::Search,
        CapabilityKindDto::Timeline,
        CapabilityKindDto::Graph,
        CapabilityKindDto::PlatformFacts,
        CapabilityKindDto::Artifacts,
    ] {
        let row = matrix
            .sources
            .iter()
            .find(|row| row.data_source_id == fixture.source.0 && row.capability == kind)
            .unwrap();
        assert_eq!(row.state, CapabilityStateDto::Ready, "{kind:?}");
        if kind != CapabilityKindDto::Catalog {
            assert!(!row.derived);
        }
    }
    let status =
        get_timeline_projection_status(&*conn, &fixture.case.case_root, &fixture.case.meta.id)
            .unwrap();
    assert_eq!(status.state, TimelineProjectionState::Complete);
    let activities = persistence_sqlite::repositories::StructureRunRepo::new(&*conn)
        .list_activities(
            &fixture.outcome.owner.key,
            &fixture.outcome.owner.attempt_id,
            persistence_sqlite::repositories::RunPageRequest::default(),
        )
        .unwrap();
    let completed_processing = activities
        .entries
        .into_iter()
        .filter_map(|row| {
            if row.registration.activity.state != ActivityState::Succeeded
                || row
                    .registration
                    .definition
                    .pointer("/work/adapterId")
                    .and_then(serde_json::Value::as_str)
                    != Some("native-processing")
            {
                return None;
            }
            row.registration
                .definition
                .pointer("/work/operationId")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .collect::<BTreeSet<_>>();
    for operation in [
        "process-graph",
        "process-platform",
        "process-artifacts",
        "process-search",
        "process-timeline",
    ] {
        assert!(
            completed_processing.contains(operation),
            "unified import did not complete {operation}: {completed_processing:?}"
        );
    }
}

#[test]
fn explicit_artifacts_and_timeline_retries_use_the_shared_runtime() {
    let fixture = import_directory();
    let mut runtime = runtime();
    let events = Arc::new(ProgressEvents::default());
    runtime.events = Some(events.clone());
    let timeline_events_before = app_services::analysis::count_timeline_events_for_case(
        &*fixture.case.write_session().unwrap(),
        &fixture.case.case_root,
        &fixture.case.meta.id,
    )
    .unwrap();
    assert!(timeline_events_before > 0);
    let timeline_before = timeline_state::read(&fixture);
    assert_eq!(timeline_before.count, timeline_events_before);
    assert_eq!(
        timeline_before.marker.as_ref().unwrap().status,
        persistence_source::store::TimelineProjectionState::Complete,
    );
    let mut timeline_run = None;
    let mut completed_task_count = 0;
    for kind in [
        post_import_service::ExecutableCapability::Artifacts,
        post_import_service::ExecutableCapability::Timeline,
    ] {
        assert!(matches!(
            post_import_service::retry_capability(
                &runtime,
                &mut app_services::cases::CaseWriteSession::open_existing(
                    &fixture.case.case_root.join("app.db")
                )
                .unwrap(),
                &fixture.case.meta.id,
                &fixture.case.case_root,
                &fixture.source.0,
                kind,
            )
            .unwrap(),
            post_import_service::RetryOutcome::Accepted
        ));
        if kind == post_import_service::ExecutableCapability::Timeline {
            timeline_run = Some(processing_run(&fixture, kind));
        }
        let completed_tasks = runtime.tasks.wait_all(Duration::from_secs(20));
        completed_task_count += completed_tasks.len();
        for (_, result) in completed_tasks {
            result.unwrap();
        }
        if kind == post_import_service::ExecutableCapability::Artifacts {
            let after_artifacts = timeline_state::read(&fixture);
            assert_eq!(after_artifacts.count, timeline_before.count);
            assert_eq!(after_artifacts.sha256, timeline_before.sha256);
            assert_eq!(after_artifacts.marker, timeline_before.marker);
            assert_eq!(
                state(&fixture, CapabilityKindDto::Search),
                CapabilityStateDto::Ready,
            );
        }
    }
    assert!(completed_task_count >= 2);
    assert_eq!(
        runtime.tasks.task_count_for_case(&fixture.case.meta.id.0),
        0
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Timeline),
        CapabilityStateDto::Ready
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Graph),
        CapabilityStateDto::Ready
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Ready
    );
    for kind in [
        post_import_service::ExecutableCapability::Artifacts,
        post_import_service::ExecutableCapability::Timeline,
    ] {
        let run = processing_run(&fixture, kind);
        let job = run.registration.job_id.as_deref().unwrap();
        let recorded = events.0.lock().unwrap();
        let changes = recorded
            .iter()
            .filter_map(|event| match event {
                ApplicationEvent::Job { job_id, change, .. } if job_id == job => Some(change),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(matches!(
            changes.first(),
            Some(import_core::pipeline::JobChange::Created(_))
        ));
        assert!(changes
            .iter()
            .any(|change| matches!(change, import_core::pipeline::JobChange::Started(_))));
        assert!(matches!(
            changes.last(),
            Some(import_core::pipeline::JobChange::Completed(_))
        ));
    }
    let analysis_progress = events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            ApplicationEvent::AnalysisExtractionProgress(progress) => Some(progress.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(!analysis_progress.is_empty());
    assert!(analysis_progress.iter().all(|event| {
        event.case_id == fixture.case.meta.id.0 && event.data_source_id == fixture.source.0
    }));
    assert!(analysis_progress
        .iter()
        .any(|event| event.phase == domain::analysis_query::AnalysisExtractionPhaseDto::Completed));
    assert_eq!(
        app_services::analysis::count_timeline_events_for_case(
            &*fixture.case.write_session().unwrap(),
            &fixture.case.case_root,
            &fixture.case.meta.id
        )
        .unwrap(),
        timeline_events_before
    );
    let capability_progress = events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|event| matches!(event, ApplicationEvent::CapabilityProgress { .. }))
        .cloned()
        .collect::<Vec<_>>();
    assert!(capability_progress.iter().any(|event| {
        matches!(event, ApplicationEvent::CapabilityProgress {
            capability: domain::capability::CapabilityKind::Timeline,
            data_source_id, phase, done, total, ..
        } if data_source_id == &fixture.source.0
            && phase == "identity" && *done > 0 && *total == Some(*done))
    }));
    assert!(capability_progress.iter().any(|event| {
        matches!(event, ApplicationEvent::CapabilityProgress {
            capability: domain::capability::CapabilityKind::Artifacts,
            data_source_id, ..
        } if data_source_id == &fixture.source.0)
    }));
    for capability in [
        domain::capability::CapabilityKind::Artifacts,
        domain::capability::CapabilityKind::Timeline,
    ] {
        let events = events.0.lock().unwrap();
        let states = events
            .iter()
            .filter_map(|event| match event {
                ApplicationEvent::CapabilityStatusChanged {
                    capability: kind,
                    state,
                    ..
                } if *kind == capability => Some(*state),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            states.first(),
            Some(&domain::capability::CapabilityState::Queued)
        );
        assert_eq!(
            states.last(),
            Some(&domain::capability::CapabilityState::Ready)
        );
    }
    let timeline_result = persisted_timeline_result(&fixture, timeline_run.as_ref().unwrap());
    assert_eq!(timeline_result.kind, NativeProcessingKind::Timeline);
    assert_eq!(timeline_result.details["alreadyProjected"], true);
    assert_eq!(timeline_result.details["fileActivityInsertedCount"], 0,);
    assert_eq!(
        timeline_result.counts.timeline_records,
        timeline_events_before
    );
    let timeline_after = timeline_state::read(&fixture);
    assert_eq!(timeline_after.count, timeline_before.count);
    assert_eq!(timeline_after.sha256, timeline_before.sha256);
    let records = timeline_result
        .manifest
        .record_sets
        .iter()
        .find(|records| records.collection == "timeline")
        .unwrap();
    assert_eq!(records.record_count, timeline_after.count);
    assert_eq!(records.records_sha256, timeline_after.sha256);
    let marker = timeline_after.marker.as_ref().unwrap();
    assert_eq!(
        marker.status,
        persistence_source::store::TimelineProjectionState::Complete
    );
    assert_eq!(
        marker.identity,
        timeline_before.marker.as_ref().unwrap().identity
    );
    assert_eq!(marker.inserted_events, timeline_events_before);
}

#[test]
fn published_artifacts_are_queryable_before_timeline_starts() {
    let fixture = import_directory_with_entries(
        DataSourcePlatform::Linux,
        &[("home/investigator/.bash_history", "pwd\nls -la\n")],
    );
    assert_eq!(fixture.outcome.state, RunState::Succeeded);
    let mut runtime = runtime();
    let events = Arc::new(ProgressEvents::default());
    runtime.events = Some(events.clone());
    prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Artifacts,
    );
    assert!(post_import_service::cancel_capability(
        &runtime,
        &mut app_services::cases::CaseWriteSession::open_existing(
            &fixture.case.case_root.join("app.db")
        )
        .unwrap(),
        &fixture.case.meta.id,
        &fixture.case.case_root,
        &fixture.source.0,
        post_import_service::ExecutableCapability::Artifacts,
    )
    .unwrap());
    post_import_service::retry_capability(
        &runtime,
        &mut app_services::cases::CaseWriteSession::open_existing(
            &fixture.case.case_root.join("app.db"),
        )
        .unwrap(),
        &fixture.case.meta.id,
        &fixture.case.case_root,
        &fixture.source.0,
        post_import_service::ExecutableCapability::Artifacts,
    )
    .unwrap();
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
    assert_eq!(
        state(&fixture, CapabilityKindDto::Timeline),
        CapabilityStateDto::Ready
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Ready
    );
    let conn = fixture.case.write_session().unwrap();
    let receipt = analysis_core::analysis_service::current_artifacts_receipt(
        &*conn,
        &fixture.case.meta.id,
        &fixture.source,
    )
    .unwrap();
    let summary = analysis_core::analysis_service::get_source_linux_summary(
        &*conn,
        &fixture.case.case_root,
        &fixture.case.meta.id,
        &fixture.source,
        &receipt,
        0,
        20,
    )
    .unwrap();
    assert_eq!(summary.bash_command_count, 2);
    assert_eq!(summary.bash_commands.len(), 2);
    assert!(events.0.lock().unwrap().iter().any(|event| {
        matches!(event, ApplicationEvent::AnalysisExtractionProgress(progress)
            if progress.category == "LinuxCommands"
                && progress.phase == domain::analysis_query::AnalysisExtractionPhaseDto::Completed
                && progress.artifact_count == 2)
    }));
}

#[test]
fn completed_capabilities_refresh_the_case_graph_publication() {
    let fixture = import_directory();
    let before = fixture
        .case
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            app_services::cases::rebuild_case_projections(
                conn,
                &fixture.case.case_root,
                &fixture.case.meta.id.0,
                &AtomicBool::new(false),
            )
            .unwrap();
            Ok(app_services::graph::get_graph_snapshot_for_case_read_only(
                conn,
                &fixture.case.case_root,
                &fixture.case.meta.id.0,
            )
            .unwrap())
        })
        .unwrap();
    assert!(before.total_nodes > 0);
    let before_jobs = fixture
        .case
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            Ok(JobRepo::new(conn)
                .list_recent(20)?
                .into_iter()
                .map(|job| job.id.0)
                .collect::<BTreeSet<_>>())
        })
        .unwrap();
    let runtime = runtime();
    prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Artifacts,
    );
    post_import_service::enqueue_case_pending(
        &runtime,
        &mut app_services::cases::CaseWriteSession::open_existing(
            &fixture.case.case_root.join("app.db"),
        )
        .unwrap(),
        &fixture.case.meta.id,
        &fixture.case.case_root,
    )
    .unwrap();
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
    let after = fixture
        .case
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            Ok(app_services::graph::get_graph_snapshot_for_case_read_only(
                conn,
                &fixture.case.case_root,
                &fixture.case.meta.id.0,
            )
            .unwrap())
        })
        .unwrap();
    assert_eq!(after.projection_status, "ready");
    assert_eq!(after.total_nodes, before.total_nodes);
    let conn = fixture.case.write_session().unwrap();
    assert_eq!(
        JobRepo::new(&*conn)
            .list_recent(20)
            .unwrap()
            .iter()
            .filter(|job| job.kind == "Case projections"
                && job.status == "completed"
                && !before_jobs.contains(&job.id.0))
            .count(),
        1
    );
}

#[test]
fn case_projection_requests_coalesce_until_source_work_finishes() {
    use app_services::cases::schedule_case_projection;
    use app_services::cases::CaseProjectionRuntime;
    let fixture = import_directory();
    let runtime = runtime();
    let root = fixture.case.case_root.clone();
    let source = fixture.source.clone();
    let case = fixture.case.meta.id.clone();
    let (entered, observed) = mpsc::channel();
    let (release, wait) = mpsc::sync_channel(0);
    runtime
        .tasks
        .spawn_scoped_parallel(
            "source-graph-writer".into(),
            TaskScope::data_source(
                &case.0,
                &source.0,
                format!(
                    "{}source-graph",
                    app_services::import::CAPABILITY_TASK_GROUP_PREFIX
                ),
            ),
            TaskPriority::Background,
            Arc::new(AtomicBool::new(false)),
            move || {
                entered.send(()).unwrap();
                wait.recv().unwrap();
                let conn =
                    persistence_source::SourceWriteSession::open_or_create(&root, &source).unwrap();
                persistence_source::repositories::GraphRepo::new(&conn)
                    .insert_nodes_batch(&[domain::GraphNode {
                        id: "published-source-node".into(),
                        case_id: case.0,
                        node_type: domain::NodeType::Artifact,
                        label: "Source result".into(),
                        summary: "Published source graph".into(),
                        tags: Vec::new(),
                        created_at: chrono::Utc::now().to_rfc3339(),
                    }])
                    .unwrap();
                Ok(())
            },
        )
        .unwrap();
    observed.recv_timeout(Duration::from_secs(2)).unwrap();
    let projections = CaseProjectionRuntime {
        tasks: Arc::clone(&runtime.tasks),
        events: None,
        requests: Arc::clone(&runtime.case_projections),
    };
    assert!(schedule_case_projection(
        &projections,
        &fixture.case.write_session().unwrap(),
        &fixture.case.meta.id.0,
        &fixture.case.case_root
    )
    .unwrap()
    .is_some());
    assert!(schedule_case_projection(
        &projections,
        &fixture.case.write_session().unwrap(),
        &fixture.case.meta.id.0,
        &fixture.case.case_root
    )
    .unwrap()
    .is_none());
    let second_root = fixture.case.case_root.clone();
    let second_source = fixture.source.clone();
    let second_case = fixture.case.meta.id.0.clone();
    runtime
        .tasks
        .spawn_scoped_parallel(
            "queued-source-graph-writer".into(),
            TaskScope::data_source(
                &second_case,
                &second_source.0,
                format!(
                    "{}queued-source-graph",
                    app_services::import::CAPABILITY_TASK_GROUP_PREFIX
                ),
            ),
            TaskPriority::Background,
            Arc::new(AtomicBool::new(false)),
            move || {
                let conn = persistence_source::SourceWriteSession::open_or_create(
                    &second_root,
                    &second_source,
                )
                .unwrap();
                persistence_source::repositories::GraphRepo::new(&conn)
                    .insert_nodes_batch(&[domain::GraphNode {
                        id: "queued-source-node".into(),
                        case_id: second_case,
                        node_type: domain::NodeType::Artifact,
                        label: "Queued source result".into(),
                        summary: "Published queued source graph".into(),
                        tags: Vec::new(),
                        created_at: chrono::Utc::now().to_rfc3339(),
                    }])
                    .unwrap();
                Ok(())
            },
        )
        .unwrap();
    release.send(()).unwrap();
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
    fixture
        .case
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            let jobs = JobRepo::new(conn).list_recent(20)?;
            assert_eq!(
                jobs.iter()
                    .filter(|job| job.kind == "Case projections")
                    .count(),
                1
            );
            let graph = app_services::graph::get_graph_snapshot_for_case_read_only(
                conn,
                &fixture.case.case_root,
                &fixture.case.meta.id.0,
            )
            .unwrap();
            assert_eq!(graph.projection_status, "ready");
            assert!(graph.total_nodes > 0);
            Ok(())
        })
        .unwrap();
}

#[test]
fn rejected_case_projection_registration_leaves_a_terminal_job() {
    let fixture = import_directory();
    let runtime = runtime();
    runtime
        .tasks
        .retire_case_and_drain(&fixture.case.meta.id.0, Duration::from_secs(1));
    let projections = app_services::cases::CaseProjectionRuntime {
        tasks: runtime.tasks,
        events: None,
        requests: runtime.case_projections,
    };
    assert!(app_services::cases::schedule_case_projection(
        &projections,
        &fixture.case.write_session().unwrap(),
        &fixture.case.meta.id.0,
        &fixture.case.case_root,
    )
    .is_err());
    fixture
        .case
        .with_write(|conn| -> persistence_sqlite::DbResult<_> {
            let job = JobRepo::new(conn)
                .list_recent(20)?
                .into_iter()
                .find(|job| job.kind == "Case projections")
                .unwrap();
            assert_eq!(job.status, "failed");
            Ok(())
        })
        .unwrap();
}

#[test]
fn requested_rebuild_uses_the_same_capability_executor_and_read_model() {
    let fixture = import_directory();
    let runtime = runtime();
    for _ in 0..2 {
        let status = post_import_service::rebuild_timeline(
            &runtime,
            &fixture.case.meta.id,
            &fixture.case.case_root,
            Some(&fixture.source.0),
        )
        .unwrap();
        assert_eq!(status.state, TimelineProjectionState::Complete);
        assert_eq!(
            state(&fixture, CapabilityKindDto::Timeline),
            CapabilityStateDto::Ready
        );
        assert_eq!(
            state(&fixture, CapabilityKindDto::Graph),
            CapabilityStateDto::Ready
        );
        assert_eq!(
            runtime.tasks.task_count_for_case(&fixture.case.meta.id.0),
            0
        );
    }
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Ready
    );
}

#[test]
fn rejected_registration_cannot_leave_a_retry_queued() {
    let fixture = import_directory();
    let runtime = runtime();
    prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Artifacts,
    );
    post_import_service::cancel_capability(
        &runtime,
        &mut app_services::cases::CaseWriteSession::open_existing(
            &fixture.case.case_root.join("app.db"),
        )
        .unwrap(),
        &fixture.case.meta.id,
        &fixture.case.case_root,
        &fixture.source.0,
        post_import_service::ExecutableCapability::Artifacts,
    )
    .unwrap();
    runtime
        .tasks
        .retire_case_and_drain(&fixture.case.meta.id.0, Duration::from_secs(1));
    assert!(post_import_service::retry_capability(
        &runtime,
        &mut app_services::cases::CaseWriteSession::open_existing(
            &fixture.case.case_root.join("app.db")
        )
        .unwrap(),
        &fixture.case.meta.id,
        &fixture.case.case_root,
        &fixture.source.0,
        post_import_service::ExecutableCapability::Artifacts,
    )
    .is_err());
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Ready
    );
    assert_eq!(
        processing_run(
            &fixture,
            post_import_service::ExecutableCapability::Artifacts
        )
        .state,
        RunState::Interrupted
    );
    assert_eq!(
        runtime.tasks.task_count_for_case(&fixture.case.meta.id.0),
        0
    );
}

#[test]
fn explicit_artifact_retry_executes_a_new_canonical_attempt() {
    let fixture = import_directory();
    let runtime = runtime();
    let before = prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Artifacts,
    );
    assert!(post_import_service::cancel_capability(
        &runtime,
        &mut app_services::cases::CaseWriteSession::open_existing(
            &fixture.case.case_root.join("app.db")
        )
        .unwrap(),
        &fixture.case.meta.id,
        &fixture.case.case_root,
        &fixture.source.0,
        post_import_service::ExecutableCapability::Artifacts,
    )
    .unwrap());
    let case = fixture.case.meta.id.clone();
    let root = fixture.case.case_root.clone();
    let source = fixture.source.clone();
    let (entered, observed) = mpsc::channel();
    let (release, wait) = mpsc::sync_channel(0);
    let source_root = root.clone();
    let source_id = source.clone();
    runtime
        .tasks
        .spawn_scoped_parallel(
            "source-read".into(),
            TaskScope::data_source(&case.0, &source.0, "source-read"),
            TaskPriority::Interactive,
            Arc::new(AtomicBool::new(false)),
            move || {
                let conn = persistence_source::SourceWriteSession::open_or_create(
                    &source_root,
                    &source_id,
                )
                .map_err(|error| error.to_string())?;
                persistence_source::test_fixtures::graph_node_count(&conn)
                    .map_err(|error| error.to_string())?;
                entered.send(()).unwrap();
                wait.recv().unwrap();
                Ok(())
            },
        )
        .unwrap();
    observed.recv_timeout(Duration::from_secs(2)).unwrap();
    let outcomes = std::thread::scope(|threads| {
        let requests = (0..2)
            .map(|_| {
                threads.spawn(|| {
                    post_import_service::retry_capability(
                        &runtime,
                        &mut app_services::cases::CaseWriteSession::open_existing(
                            &root.join("app.db"),
                        )
                        .unwrap(),
                        &case,
                        &root,
                        &source.0,
                        post_import_service::ExecutableCapability::Artifacts,
                    )
                    .unwrap()
                })
            })
            .collect::<Vec<_>>();
        requests
            .into_iter()
            .map(|request| request.join().unwrap())
            .collect::<Vec<_>>()
    });
    release.send(()).unwrap();
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, post_import_service::RetryOutcome::Accepted))
            .count(),
        1
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| matches!(outcome, post_import_service::RetryOutcome::AlreadyActive))
            .count(),
        1
    );
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
    let after = processing_run(
        &fixture,
        post_import_service::ExecutableCapability::Artifacts,
    );
    assert_eq!(before.key(), after.key());
    assert_eq!(after.attempt_number, before.attempt_number + 1);
    assert_ne!(
        before.registration.owner.attempt_id,
        after.registration.owner.attempt_id
    );
    assert_eq!(after.state, RunState::Succeeded);
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Ready
    );
}

#[test]
fn android_partial_extraction_publishes_available_facts_and_a_partial_capability() {
    let fixture = import_directory_with_entries(
        DataSourcePlatform::Android,
        &[
            ("system/build.prop", "ro.product.model=Inspection phone\n"),
            ("system/packages.xml", "<packages><package"),
        ],
    );
    assert_eq!(fixture.outcome.state, RunState::Partial);
    let runtime = runtime();
    prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Artifacts,
    );
    post_import_service::enqueue_case_pending(
        &runtime,
        &mut app_services::cases::CaseWriteSession::open_existing(
            &fixture.case.case_root.join("app.db"),
        )
        .unwrap(),
        &fixture.case.meta.id,
        &fixture.case.case_root,
    )
    .unwrap();
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
    assert_eq!(
        runtime.tasks.task_count_for_case(&fixture.case.meta.id.0),
        0
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Partial
    );
    let conn = fixture.case.write_session().unwrap();
    let receipt = analysis_core::analysis_service::current_artifacts_receipt(
        &*conn,
        &fixture.case.meta.id,
        &fixture.source,
    )
    .unwrap();
    let facts = analysis_core::analysis_service::get_source_android_device_info(
        &*conn,
        &fixture.case.case_root,
        &fixture.case.meta.id,
        &fixture.source,
        &receipt,
    )
    .unwrap();
    assert_eq!(facts.model.as_deref(), Some("Inspection phone"));
}

#[test]
fn case_open_resumes_original_queued_attempt_after_job_recovery() {
    let fixture = import_directory();
    let before = prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Artifacts,
    );
    let original_job = domain::JobId(before.registration.job_id.clone().unwrap());
    {
        let conn = fixture.case.write_session().unwrap();
        let recovered = app_services::tasks::recover_interrupted_jobs(&*conn).unwrap();
        assert!(!recovered.recovered_job_ids.contains(&original_job.0));
        let job = JobRepo::new(&*conn)
            .find_by_id(&original_job)
            .unwrap()
            .unwrap();
        assert_eq!(job.status, "pending");
        assert_eq!(
            StructureRunRepo::new(&*conn)
                .get(before.key())
                .unwrap()
                .unwrap()
                .state,
            RunState::Queued
        );
    }
    let runtime = runtime();
    assert_eq!(
        post_import_service::enqueue_case_pending(
            &runtime,
            &mut app_services::cases::CaseWriteSession::open_existing(
                &fixture.case.case_root.join("app.db")
            )
            .unwrap(),
            &fixture.case.meta.id,
            &fixture.case.case_root,
        )
        .unwrap(),
        1
    );
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
    let after = processing_run(
        &fixture,
        post_import_service::ExecutableCapability::Artifacts,
    );
    assert_eq!(after.key(), before.key());
    assert_eq!(after.attempt_number, before.attempt_number);
    assert_eq!(after.registration.owner, before.registration.owner);
    assert_eq!(
        after.registration.job_id.as_deref(),
        Some(original_job.0.as_str())
    );
    assert_eq!(after.state, RunState::Succeeded);
    let conn = fixture.case.write_session().unwrap();
    assert_eq!(
        JobRepo::new(&*conn)
            .find_by_id(&domain::JobId(after.registration.job_id.unwrap()))
            .unwrap()
            .unwrap()
            .status,
        "completed"
    );
}

#[test]
fn queued_processing_runs_are_cancelled_before_source_retirement() {
    let fixture = import_directory();
    let runtime = runtime();
    prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Artifacts,
    );
    prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Timeline,
    );
    let mut conn =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.case.db_path()).unwrap();
    assert_eq!(
        case_service::mark_open_capabilities_cancelled(&mut conn, &fixture.case.meta.id.0).unwrap(),
        2
    );
    for kind in [
        post_import_service::ExecutableCapability::Artifacts,
        post_import_service::ExecutableCapability::Timeline,
    ] {
        let run = processing_run(&fixture, kind);
        assert_eq!(
            persistence_sqlite::repositories::StructureRunControlRepo::new(&conn)
                .snapshot(&run.registration.owner)
                .unwrap()
                .cancellation,
            Some(persistence_sqlite::repositories::RunControlScope::Run)
        );
        assert_eq!(run.state, RunState::Cancelled);
        assert_eq!(
            JobRepo::new(&conn)
                .find_by_id(&domain::JobId(run.registration.job_id.unwrap()))
                .unwrap()
                .unwrap()
                .status,
            "cancelled"
        );
    }
    assert!(
        case_service::close_case_drain(&mut conn, &fixture.case.meta.id.0, 0)
            .unwrap()
            .fully_drained
    );
    runtime.tasks.retire_source_and_drain(
        &fixture.case.meta.id.0,
        &fixture.source.0,
        Duration::from_secs(5),
    );
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
    assert_eq!(
        runtime.tasks.task_count_for_case(&fixture.case.meta.id.0),
        0
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Timeline),
        CapabilityStateDto::Ready
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Ready
    );
}

#[test]
fn closing_queued_rebuilds_preserves_results_and_exposes_each_attempt() {
    use persistence_sqlite::repositories::SourceCapabilityRepo;
    use structure_runtime::intake::NativeProcessingSelection;
    let fixture = import_directory();
    let artifacts = prepare_processing(&fixture, NativeProcessingSelection::Artifacts);
    let timeline = prepare_processing(&fixture, NativeProcessingSelection::Timeline);
    let mut conn = fixture.case.write_session().unwrap();
    let before = SourceCapabilityRepo::new(&*conn)
        .list_for_case(&fixture.case.meta.id.0)
        .unwrap();
    for (run, progress) in [(&artifacts, 11), (&timeline, 77)] {
        JobRepo::new(&*conn)
            .update_progress(
                &domain::JobId(run.registration.job_id.clone().unwrap()),
                progress,
                "Queued rebuild",
            )
            .unwrap();
    }
    let matrix = capability_service::derive_capability_matrix(
        &*conn,
        &fixture.case.case_root,
        &fixture.case.meta.id,
    )
    .unwrap();
    for (kind, run, progress) in [
        (CapabilityKindDto::Artifacts, &artifacts, 11),
        (CapabilityKindDto::Timeline, &timeline, 77),
    ] {
        let row = matrix
            .sources
            .iter()
            .find(|row| row.capability == kind)
            .unwrap();
        assert_eq!(row.state, CapabilityStateDto::Ready);
        let attempt = row.active_attempt.as_ref().unwrap();
        assert_eq!(attempt.run_id, run.key().run_id);
        assert_eq!(attempt.attempt_id, run.registration.owner.attempt_id);
        assert_eq!(attempt.progress.as_ref().unwrap().done, progress);
    }
    assert_eq!(
        case_service::mark_open_capabilities_cancelled(&mut conn, &fixture.case.meta.id.0).unwrap(),
        2
    );
    assert_eq!(
        SourceCapabilityRepo::new(&*conn)
            .list_for_case(&fixture.case.meta.id.0)
            .unwrap(),
        before
    );
    let matrix = capability_service::derive_capability_matrix(
        &*conn,
        &fixture.case.case_root,
        &fixture.case.meta.id,
    )
    .unwrap();
    for row in matrix.sources {
        if matches!(
            row.capability,
            CapabilityKindDto::Artifacts | CapabilityKindDto::Timeline
        ) {
            assert_eq!(row.state, CapabilityStateDto::Ready);
            assert!(row.active_attempt.is_none());
        }
    }
}

#[test]
fn search_publication_faults_allow_open_and_rebuild_from_the_catalog() {
    for fault in ["missing-index", "missing-marker", "wrong-generation"] {
        let fixture = import_directory();
        let connection = fixture.case.write_session().unwrap();
        let search_state = || {
            capability_service::derive_capability_matrix(
                &*connection,
                &fixture.case.case_root,
                &fixture.case.meta.id,
            )
            .unwrap()
            .sources
            .into_iter()
            .find(|row| row.capability == CapabilityKindDto::Search)
            .unwrap()
            .state
        };
        let path = source_db::registered_source_index_dir(
            &*connection,
            &fixture.case.case_root,
            &fixture.source,
        )
        .unwrap();
        app_services::search::clear_source_file_search_cache(
            &fixture.case.case_root,
            &fixture.source.0,
        )
        .unwrap();
        match fault {
            "missing-index" => std::fs::rename(&path, path.with_extension("unavailable")).unwrap(),
            "wrong-generation" => {
                let next = path.with_extension("replacement");
                let index = search::SearchIndex::create(&next).unwrap();
                index.metadata_writer().unwrap().commit().unwrap();
                drop(index);
                import_core::processing::replace_index_generation(&next, &path).unwrap();
            }
            "missing-marker" => {
                let handle = persistence_source::runtime::open_source_read_write(
                    &fixture.case.case_root,
                    &fixture.source.0,
                )
                .unwrap();
                handle
                    .source_store()
                    .database()
                    .write_batch(
                        &[persistence_source::test_fixtures::WriteAction::Delete {
                            keyspace: persistence_source::test_fixtures::KeyspaceName::Meta,
                            key: persistence_source::test_fixtures::encode_key(
                                "search",
                                &[persistence_source::test_fixtures::KeyPart::Text(
                                    fixture.source.0.clone(),
                                )],
                            )
                            .unwrap(),
                        }],
                        persistence_source::store::PersistMode::SyncAll,
                    )
                    .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(
            case_service::open_case(&fixture.case.case_root).is_ok(),
            "{fault}"
        );
        assert!(!app_services::search::is_current(
            &*connection,
            &fixture.case.case_root,
            &fixture.source
        )
        .unwrap());
        assert_eq!(search_state(), CapabilityStateDto::Stale, "{fault}");
        let runtime = runtime();
        post_import_service::rebuild_invalid_search_indexes(
            &runtime,
            &fixture.case.case_root,
            &fixture.case.meta.id,
        )
        .unwrap();
        loop {
            for (_, result) in runtime.tasks.wait_all(Duration::from_secs(30)) {
                result.unwrap();
            }
            if runtime.tasks.task_count_for_case(&fixture.case.meta.id.0) == 0 {
                break;
            }
        }
        assert!(
            app_services::search::is_current(
                &*connection,
                &fixture.case.case_root,
                &fixture.source
            )
            .unwrap(),
            "{fault}"
        );
        assert_eq!(search_state(), CapabilityStateDto::Ready, "{fault}");
    }
}

#[test]
fn graph_write_failure_keeps_the_published_generation_and_retry_completes() {
    let fixture = import_directory();
    let source = persistence_source::SourceWriteSession::open_or_create(
        &fixture.case.case_root,
        &fixture.source,
    )
    .unwrap();
    let before =
        persistence_source::control::bound_source_generation_root(&source, &fixture.source)
            .unwrap();
    let published_before = timeline_state::read(&fixture);
    let conn = case_service::open_existing_case_read_only(&fixture.case.db_path()).unwrap();
    let status_before =
        get_timeline_projection_status(&conn, &fixture.case.case_root, &fixture.case.meta.id)
            .unwrap()
            .state;
    assert_eq!(status_before, TimelineProjectionState::Complete);
    persistence_source::test_fixtures::set_timeline_graph_insert_failure(&source, true).unwrap();
    assert!(app_services::import::rebuild_timeline(
        &runtime(),
        &fixture.case.meta.id,
        &fixture.case.case_root,
        Some(&fixture.source.0)
    )
    .is_err());
    assert_eq!(
        persistence_source::control::bound_source_generation_root(&source, &fixture.source)
            .unwrap(),
        before
    );
    // Failure belongs to the new attempt, not the published generation.
    assert_eq!(
        get_timeline_projection_status(&conn, &fixture.case.case_root, &fixture.case.meta.id)
            .unwrap()
            .state,
        status_before
    );
    let published_after = timeline_state::read(&fixture);
    assert_eq!(published_after.count, published_before.count);
    assert_eq!(published_after.sha256, published_before.sha256);
    drop(conn);
    persistence_source::test_fixtures::set_timeline_graph_insert_failure(&source, false).unwrap();
    let status = app_services::import::rebuild_timeline(
        &runtime(),
        &fixture.case.meta.id,
        &fixture.case.case_root,
        Some(&fixture.source.0),
    )
    .unwrap();
    assert_eq!(status.state, TimelineProjectionState::Complete);
    assert!(status
        .sources
        .iter()
        .any(|row| row.data_source_id == fixture.source.0 && row.inserted_events > 0));
}

#[test]
fn recovery_publishes_interrupted_attempt_before_enqueuing_its_replacement() {
    for automatic in [false, true] {
        let fixture = import_directory();
        let runtime = runtime();
        let run = prepare_processing(
            &fixture,
            structure_runtime::intake::NativeProcessingSelection::Artifacts,
        );
        let owner = &run.registration.owner;
        let mut connection = fixture.case.write_session().unwrap();
        let runs = StructureRunRepo::new(&*connection);
        runs.transition(owner, RunState::Queued, RunState::Running)
            .unwrap();
        if !automatic {
            runs.transition(owner, RunState::Running, RunState::Interrupted)
                .unwrap();
        }
        assert!(
            persistence_sqlite::repositories::StructureLifecycleRepo::new(&*connection)
                .get_publication(owner)
                .unwrap()
                .is_none()
        );
        if automatic {
            assert_eq!(
                post_import_service::enqueue_case_pending(
                    &runtime,
                    &mut connection,
                    &fixture.case.meta.id,
                    &fixture.case.case_root,
                )
                .unwrap(),
                1
            );
        } else {
            assert!(matches!(
                post_import_service::retry_capability(
                    &runtime,
                    &mut connection,
                    &fixture.case.meta.id,
                    &fixture.case.case_root,
                    &fixture.source.0,
                    post_import_service::ExecutableCapability::Artifacts,
                )
                .unwrap(),
                post_import_service::RetryOutcome::Accepted
            ));
        }
        let receipt = persistence_sqlite::repositories::StructureLifecycleRepo::new(&*connection)
            .get_publication(owner)
            .unwrap()
            .unwrap();
        assert_eq!(receipt.status, "published");
        drop(connection);
        for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
            result.unwrap();
        }
        let recovered = processing_run(
            &fixture,
            post_import_service::ExecutableCapability::Artifacts,
        );
        assert_eq!(recovered.attempt_number, run.attempt_number + 1);
        assert_eq!(recovered.state, RunState::Succeeded);
    }
}
