use app_services::import_analysis::ImportAnalysisMode;
use app_services::timeline_service::{
    get_timeline_projection_status, rebuild_timeline_projection, TimelineProjectionPolicy,
};
use app_services::{
    capability_service, case_service, post_import_service, source_db,
    task_runtime::{TaskManager, TaskPriority, TaskScope},
};
use domain::{
    structure::{ActivityState, RunState},
    DataSourceId, DataSourcePlatform,
};
use import_core::native_processing_service::{NativeProcessingKind, NativeProcessingResult};
use persistence_source::analysis_results::{
    read_analysis_result_with_scope, AnalysisResultRef, AnalysisResultScope,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    job_repo::JobRepo,
    source_capability_repo::SourceCapabilityRepo,
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use std::collections::BTreeSet;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::Duration;
use transport::dto::{CapabilityKindDto, CapabilityStateDto, TimelineProjectionStateDto};

#[path = "support/unified_import_fixture.rs"]
mod unified_import_fixture;

struct ImportedCase {
    _root: tempfile::TempDir,
    case: app_services::active_case::ActiveCase,
    source: DataSourceId,
    outcome: unified_import_fixture::ImportOutcome,
}

#[derive(Default)]
struct ProgressEvents(Mutex<Vec<transport::events::EventEnvelope<serde_json::Value>>>);

impl post_import_service::ApplicationEventSink for ProgressEvents {
    fn emit(
        &self,
        event: &transport::events::EventEnvelope<serde_json::Value>,
    ) -> std::io::Result<()> {
        self.0.lock().unwrap().push(event.clone());
        Ok(())
    }
}

fn import_directory() -> ImportedCase {
    import_directory_with_entries(
        DataSourcePlatform::Windows,
        &[("document.txt", "investigation text\n")],
    )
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
        .with_conn(|conn| {
            let config = app_services::import_precheck::prepare_import_source_config_from_path(
                &evidence.to_string_lossy(),
                platform,
            )
            .unwrap();
            let job = JobRepo::new(conn).create(&case.meta.id.0, "directory import")?;
            let outcome = unified_import_fixture::execute_terminal(
                conn, &case.meta.id, &case.case_root, config, &job,
                unified_import_fixture::ImportSettings {
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
                analysis_mode: ImportAnalysisMode::MetadataOnly,
                cancel: &Arc::new(AtomicBool::new(false)),
                capabilities: &app_services::structure_run_capabilities::StructureRunCapabilityPort::ordinary(),
            })
            .unwrap();
            assert_eq!(outcome.state, RunState::Succeeded);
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
    post_import_service::PostImportRuntime {
        tasks: Arc::new(TaskManager::new()),
        capabilities: Arc::new(
            app_services::structure_run_capabilities::StructureRunCapabilityPort::ordinary(),
        ),
        events: None,
    }
}

fn state(fixture: &ImportedCase, kind: CapabilityKindDto) -> CapabilityStateDto {
    let conn = fixture.case.connection().unwrap();
    capability_service::derive_capability_matrix(
        &conn,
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

fn capability_revision(fixture: &ImportedCase, capability: &str) -> i64 {
    let conn = fixture.case.connection().unwrap();
    SourceCapabilityRepo::new(&conn)
        .get(&fixture.case.meta.id.0, &fixture.source.0, capability)
        .unwrap()
        .unwrap()
        .revision
}

fn persisted_timeline_result(
    fixture: &ImportedCase,
    client_request_key: &str,
) -> NativeProcessingResult {
    let conn = fixture.case.connection().unwrap();
    let run = StructureRunRepo::new(&conn)
        .find_by_client_key(&fixture.case.meta.id.0, client_request_key)
        .unwrap()
        .unwrap();
    let owner = &run.registration.owner;
    let activities = StructureRunRepo::new(&conn)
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
        let checkpoint = StructureRunRepo::new(&conn)
            .get_checkpoint(
                &owner.key,
                &owner.attempt_id,
                &row.registration.activity.work_key,
                receipt_id,
            )
            .unwrap()
            .unwrap();
        let StoredStructureReceipt::Snapshot(receipt) = StructureReceiptRepo::new(&conn)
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
    let conn = fixture.case.connection().unwrap();
    let matrix = capability_service::derive_capability_matrix(
        &conn,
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
        assert_eq!(row.state, CapabilityStateDto::Ready);
        if kind != CapabilityKindDto::Catalog {
            assert!(!row.derived);
        }
    }
    let status =
        get_timeline_projection_status(&conn, &fixture.case.case_root, &fixture.case.meta.id)
            .unwrap();
    assert_eq!(status.state, TimelineProjectionStateDto::Complete);
    let activities =
        persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(&conn)
            .list_activities(
                &fixture.outcome.owner.key,
                &fixture.outcome.owner.attempt_id,
                persistence_sqlite::repositories::structure_run_repo::RunPageRequest::default(),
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
    let timeline_events_before = app_services::timeline_service::count_timeline_events_for_case(
        &fixture.case.connection().unwrap(),
        &fixture.case.case_root,
        &fixture.case.meta.id,
    )
    .unwrap();
    assert!(timeline_events_before > 0);
    let mut timeline_request_key = None;
    for kind in [
        post_import_service::ExecutableCapability::Artifacts,
        post_import_service::ExecutableCapability::Timeline,
    ] {
        let revision = capability_revision(&fixture, kind.wire());
        let request_key = format!(
            "source-processing:{}:{}:{}",
            fixture.source.0,
            kind.wire(),
            revision + 1
        );
        assert!(matches!(
            post_import_service::retry_capability(
                &runtime,
                &fixture.case.meta.id,
                &fixture.case.case_root,
                &fixture.source.0,
                kind,
            )
            .unwrap(),
            post_import_service::RetryOutcome::Accepted
        ));
        if kind == post_import_service::ExecutableCapability::Timeline {
            timeline_request_key = Some(request_key);
        }
    }
    let completed_tasks = runtime.tasks.wait_all(Duration::from_secs(20));
    assert!(completed_tasks.len() >= 2);
    for (_, result) in completed_tasks {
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
        state(&fixture, CapabilityKindDto::Graph),
        CapabilityStateDto::Ready
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Ready
    );
    let analysis_progress = events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|event| event.topic == transport::events::EventTopic::AnalysisExtractionProgress)
        .map(|event| {
            serde_json::from_value::<transport::dto::AnalysisExtractionProgressDto>(
                event.payload.clone(),
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    assert!(!analysis_progress.is_empty());
    assert!(analysis_progress.iter().all(|event| {
        event.case_id == fixture.case.meta.id.0 && event.data_source_id == fixture.source.0
    }));
    assert!(analysis_progress
        .iter()
        .any(|event| event.phase == transport::dto::AnalysisExtractionPhaseDto::Completed));
    assert!(
        app_services::timeline_service::count_timeline_events_for_case(
            &fixture.case.connection().unwrap(),
            &fixture.case.case_root,
            &fixture.case.meta.id
        )
        .unwrap()
            == timeline_events_before
    );
    let progress = events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|event| event.payload.get("stages").is_some())
        .map(|event| {
            serde_json::from_value::<transport::dto::TaskProgressDto>(event.payload.clone())
                .unwrap()
        })
        .collect::<Vec<_>>();
    for kind in [
        transport::dto::TaskProgressKindDto::Analysis,
        transport::dto::TaskProgressKindDto::Timeline,
    ] {
        let completed = progress
            .iter()
            .rev()
            .find(|event| event.kind == kind)
            .unwrap();
        assert_eq!(
            completed.state,
            transport::dto::TaskProgressStateDto::Completed
        );
        assert_eq!(completed.progress, 100);
        if kind == transport::dto::TaskProgressKindDto::Timeline {
            let identity = progress
                .iter()
                .rev()
                .find(|event| {
                    event.kind == kind
                        && event.work == Some(transport::dto::TaskProgressWorkDto::TimelineIdentity)
                })
                .expect("real timeline identity work event");
            assert_eq!(identity.stage, transport::dto::TaskStageKeyDto::Prepare);
            assert_eq!(identity.total_units, Some(identity.completed_units));
            assert!(identity.completed_units > 0);
            assert_eq!(
                identity.data_source_id.as_deref(),
                Some(fixture.source.0.as_str())
            );
        }
        assert_eq!(
            completed.data_source_id.as_deref(),
            Some(fixture.source.0.as_str())
        );
    }
    let capability_progress = events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|event| event.topic == transport::events::EventTopic::CapabilityProgress)
        .map(|event| event.payload.clone())
        .collect::<Vec<_>>();
    assert!(capability_progress.iter().any(|event| {
        event["capability"] == "timeline"
            && event["dataSourceId"].as_str() == Some(fixture.source.0.as_str())
            && event.get("done").is_some()
    }));
    assert!(capability_progress.iter().any(|event| {
        event["capability"] == "artifacts"
            && event["dataSourceId"].as_str() == Some(fixture.source.0.as_str())
    }));
    let timeline_result =
        persisted_timeline_result(&fixture, timeline_request_key.as_deref().unwrap());
    assert_eq!(timeline_result.kind, NativeProcessingKind::Timeline);
    assert_eq!(timeline_result.details["alreadyProjected"], true);
    assert_eq!(timeline_result.details["fileActivityInsertedCount"], 0);
    assert_eq!(
        timeline_result.counts.timeline_records,
        timeline_events_before
    );
}

#[test]
fn published_artifacts_are_queryable_before_timeline_starts() {
    let fixture = import_directory_with_entries(
        DataSourcePlatform::Linux,
        &[("home/investigator/.bash_history", "pwd\nls -la\n")],
    );
    let mut runtime = runtime();
    let events = Arc::new(ProgressEvents::default());
    runtime.events = Some(events.clone());
    assert!(post_import_service::cancel_capability(
        &runtime,
        &fixture.case.meta.id,
        &fixture.case.case_root,
        &fixture.source.0,
        post_import_service::ExecutableCapability::Artifacts,
    )
    .unwrap());
    post_import_service::retry_capability(
        &runtime,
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
        CapabilityStateDto::Queued
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Ready
    );
    let conn = fixture.case.connection().unwrap();
    let summary = app_services::analysis_service::get_source_linux_summary(
        &conn,
        &fixture.case.case_root,
        &fixture.case.meta.id,
        &fixture.source,
        0,
        20,
    )
    .unwrap();
    assert_eq!(summary.bash_command_count, 2);
    assert_eq!(summary.bash_commands.len(), 2);
    assert!(events.0.lock().unwrap().iter().any(|event| {
        event.topic == transport::events::EventTopic::AnalysisExtractionProgress
            && event.payload["category"] == "LinuxCommands"
            && event.payload["phase"] == "completed"
            && event.payload["artifactCount"] == 2
    }));
}

#[test]
fn completed_capabilities_refresh_the_case_graph_publication() {
    let fixture = import_directory();
    let before = fixture
        .case
        .with_conn(|conn| {
            app_services::case_projection_service::rebuild_case_projections(
                conn,
                &fixture.case.case_root,
                &fixture.case.meta.id.0,
                &AtomicBool::new(false),
            )
            .unwrap();
            Ok(
                app_services::graph_service::get_graph_snapshot_for_case_read_only(
                    conn,
                    &fixture.case.case_root,
                    &fixture.case.meta.id.0,
                )
                .unwrap(),
            )
        })
        .unwrap();
    let runtime = runtime();
    post_import_service::enqueue_case_pending(
        &runtime,
        &fixture.case.meta.id,
        &fixture.case.case_root,
    )
    .unwrap();
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
    let after = fixture
        .case
        .with_conn(|conn| {
            Ok(
                app_services::graph_service::get_graph_snapshot_for_case_read_only(
                    conn,
                    &fixture.case.case_root,
                    &fixture.case.meta.id.0,
                )
                .unwrap(),
            )
        })
        .unwrap();
    assert_eq!(after.projection_status, "ready");
    assert!(after.total_nodes > before.total_nodes);
}

#[test]
fn case_projection_requests_coalesce_until_source_work_finishes() {
    use app_services::case_projection_service::{schedule_case_projection, CaseProjectionRuntime};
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
                    app_services::post_import_service::CAPABILITY_TASK_GROUP_PREFIX
                ),
            ),
            TaskPriority::Background,
            Arc::new(AtomicBool::new(false)),
            move || {
                entered.send(()).unwrap();
                wait.recv().unwrap();
                let conn = source_db::open_source_db(&root, &source).unwrap();
                persistence_sqlite::repositories::graph_repo::GraphRepo::new(&conn)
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
    };
    assert!(schedule_case_projection(
        &projections,
        &fixture.case.meta.id.0,
        &fixture.case.case_root
    )
    .unwrap()
    .is_some());
    assert!(schedule_case_projection(
        &projections,
        &fixture.case.meta.id.0,
        &fixture.case.case_root
    )
    .unwrap()
    .is_none());
    release.send(()).unwrap();
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
    fixture
        .case
        .with_conn(|conn| {
            let jobs = JobRepo::new(conn).list_recent(20)?;
            assert_eq!(
                jobs.iter()
                    .filter(|job| job.kind == "Case projections")
                    .count(),
                1
            );
            let graph = app_services::graph_service::get_graph_snapshot_for_case_read_only(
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
    let projections = app_services::case_projection_service::CaseProjectionRuntime {
        tasks: runtime.tasks,
        events: None,
    };
    assert!(
        app_services::case_projection_service::schedule_case_projection(
            &projections,
            &fixture.case.meta.id.0,
            &fixture.case.case_root,
        )
        .is_err()
    );
    fixture
        .case
        .with_conn(|conn| {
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
        assert_eq!(status.state, TimelineProjectionStateDto::Complete);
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
        CapabilityStateDto::Queued
    );
}

#[test]
fn rejected_registration_cannot_leave_a_retry_queued() {
    let fixture = import_directory();
    let runtime = runtime();
    post_import_service::cancel_capability(
        &runtime,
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
        &fixture.case.meta.id,
        &fixture.case.case_root,
        &fixture.source.0,
        post_import_service::ExecutableCapability::Artifacts,
    )
    .is_err());
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Cancelled
    );
    assert_eq!(
        runtime.tasks.task_count_for_case(&fixture.case.meta.id.0),
        0
    );
}

#[test]
fn explicit_artifact_retry_executes_a_new_canonical_attempt() {
    use persistence_sqlite::repositories::processing_phase_repo::{
        DataSourceProcessingPhaseRepo, ProcessingPhase,
    };
    let fixture = import_directory();
    let runtime = runtime();
    post_import_service::enqueue_case_pending(
        &runtime,
        &fixture.case.meta.id,
        &fixture.case.case_root,
    )
    .unwrap();
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
    let conn = fixture.case.connection().unwrap();
    let repo = DataSourceProcessingPhaseRepo::new(&conn);
    let before = repo
        .find(&fixture.source, ProcessingPhase::Artifacts)
        .unwrap()
        .unwrap();
    assert!(matches!(
        post_import_service::retry_capability(
            &runtime,
            &fixture.case.meta.id,
            &fixture.case.case_root,
            &fixture.source.0,
            post_import_service::ExecutableCapability::Artifacts,
        )
        .unwrap(),
        post_import_service::RetryOutcome::Accepted
    ));
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
    let after = repo
        .find(&fixture.source, ProcessingPhase::Artifacts)
        .unwrap()
        .unwrap();
    assert_ne!(before.attempt_id, after.attempt_id);
    drop(conn);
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
    let runtime = runtime();
    post_import_service::enqueue_case_pending(
        &runtime,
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
    let conn = fixture.case.connection().unwrap();
    let facts = app_services::analysis_service::get_source_android_device_info(
        &conn,
        &fixture.case.case_root,
        &fixture.case.meta.id,
        &fixture.source,
    )
    .unwrap();
    assert_eq!(facts.model.as_deref(), Some("Inspection phone"));
}

#[test]
fn case_retirement_revokes_and_drains_queued_capabilities() {
    let fixture = import_directory();
    let runtime = runtime();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let (entered, observed) = mpsc::channel();
    runtime
        .tasks
        .spawn_scoped_parallel(
            "source-operation".into(),
            TaskScope::data_source(
                &fixture.case.meta.id.0,
                &fixture.source.0,
                "source-operation",
            ),
            TaskPriority::Interactive,
            cancel,
            move || {
                entered.send(()).unwrap();
                while !worker_cancel.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                Ok(())
            },
        )
        .unwrap();
    observed.recv_timeout(Duration::from_secs(2)).unwrap();
    post_import_service::enqueue_case_pending(
        &runtime,
        &fixture.case.meta.id,
        &fixture.case.case_root,
    )
    .unwrap();
    let conn = fixture.case.connection().unwrap();
    assert_eq!(
        case_service::mark_open_capabilities_cancelled(&conn, &fixture.case.meta.id.0).unwrap(),
        2
    );
    drop(conn);
    runtime
        .tasks
        .retire_case_and_drain(&fixture.case.meta.id.0, Duration::from_secs(5));
    assert_eq!(
        runtime.tasks.task_count_for_case(&fixture.case.meta.id.0),
        0
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Timeline),
        CapabilityStateDto::Cancelled
    );
    assert_eq!(
        state(&fixture, CapabilityKindDto::Artifacts),
        CapabilityStateDto::Cancelled
    );
}

#[test]
fn graph_write_failure_keeps_the_published_generation_and_retry_completes() {
    let fixture = import_directory();
    let conn = fixture.case.connection().unwrap();
    let source = source_db::open_source_db(&fixture.case.case_root, &fixture.source).unwrap();
    let before =
        persistence_source::control::bound_source_generation_root(&source, &fixture.source)
            .unwrap();
    source.execute_batch("CREATE TRIGGER reject_timeline_graph BEFORE INSERT ON graph_nodes WHEN NEW.node_type = 'timeline_event' BEGIN SELECT RAISE(FAIL, 'graph write rejected'); END;").unwrap();
    let cancel = AtomicBool::new(false);
    assert!(rebuild_timeline_projection(
        &conn,
        &fixture.case.case_root,
        &fixture.case.meta.id,
        Some(&fixture.source.0),
        TimelineProjectionPolicy::default(),
        &cancel
    )
    .is_err());
    assert_eq!(
        persistence_source::control::bound_source_generation_root(&source, &fixture.source)
            .unwrap(),
        before
    );
    assert_eq!(
        get_timeline_projection_status(&conn, &fixture.case.case_root, &fixture.case.meta.id)
            .unwrap()
            .state,
        TimelineProjectionStateDto::Deferred
    );
    source
        .execute_batch("DROP TRIGGER reject_timeline_graph")
        .unwrap();
    let status = rebuild_timeline_projection(
        &conn,
        &fixture.case.case_root,
        &fixture.case.meta.id,
        Some(&fixture.source.0),
        TimelineProjectionPolicy::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(status.state, TimelineProjectionStateDto::Complete);
    assert!(status
        .sources
        .iter()
        .any(|row| row.data_source_id == fixture.source.0 && row.inserted_events > 0));
}
