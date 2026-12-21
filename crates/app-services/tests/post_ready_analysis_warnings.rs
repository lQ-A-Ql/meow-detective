use analysis_core::analysis_service;
use app_services::cases as case_service;
use app_services::import as post_import_service;
use app_services::import as structure_run_capabilities;
use domain::DataSourcePlatform;
use import_core::pipeline::ApplicationEvent;
#[path = "support/bound_analysis.rs"]
mod bound_analysis;
#[path = "support/bound_analysis_baseline.rs"]
mod bound_analysis_baseline;
use import_core::pipeline as import_precheck;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::SourceCapabilityRepo;
use source_kernel::task_runtime;
use std::sync::{atomic::AtomicBool, Arc, Mutex};
use std::time::Duration;

#[path = "support/unified_import_fixture.rs"]
mod unified_import;

#[derive(Default)]
struct ProgressEvents(Mutex<Vec<ApplicationEvent>>);

impl post_import_service::ApplicationEventSink for ProgressEvents {
    fn emit(&self, event: &ApplicationEvent) -> std::io::Result<()> {
        self.0.lock().unwrap().push(event.clone());
        Ok(())
    }
}

impl structure_runtime::runs::NativeProcessingProgress for ProgressEvents {
    fn run_changed(&self, _: &domain::structure_query::RunSignal) {}

    fn analysis(&self, progress: domain::analysis_query::AnalysisExtractionProgressDto) {
        import_core::pipeline::publish_application_event(
            Some(self),
            ApplicationEvent::AnalysisExtractionProgress(progress),
        )
        .unwrap();
    }

    fn timeline(&self, _: &str, _: &str, _: domain::import::TimelineWork, _: u64, _: Option<u64>) {}
}

#[test]
fn managed_analysis_preserves_corrupt_input_warnings_and_reuses_diagnostic_checkpoints() {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/post-ready-analysis-warnings");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::tempdir_in(workspace).unwrap();
    let evidence = directory.path().join("evidence");
    let config = evidence.join("Windows/System32/config");
    std::fs::create_dir_all(&config).unwrap();
    let invalid_hive = config.join("SYSTEM");
    std::fs::write(&invalid_hive, b"regf").unwrap();
    let original = std::fs::read(&invalid_hive).unwrap();
    let active = case_service::create_case(
        &directory.path().join("cases"),
        "managed-analysis-warnings",
        None,
    )
    .unwrap();
    let events = Arc::new(ProgressEvents::default());
    let source = active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let job = JobRepo::new(connection).create(&active.meta.id.0, "warning regression")?;
            JobRepo::new(connection).start(&job)?;
            let config = import_precheck::prepare_import_source_config_from_path(
                evidence.to_str().unwrap(),
                DataSourcePlatform::Windows,
            )
            .unwrap();
            let cancel = Arc::new(AtomicBool::new(false));
            let capabilities = structure_run_capabilities::StructureRunCapabilityPort::ordinary()
                .with_processing_progress(events.clone());
            let outcome = unified_import::execute_terminal(
                connection,
                &active.meta.id,
                &active.case_root,
                config,
                &job,
                unified_import::ImportSettings {
                    cancel: &cancel,
                    max_import_workers: Some(1),
                    max_analysis_workers: Some(1),
                    analysis_mode: ImportAnalysisMode::MetadataOnly,
                    capabilities: &capabilities,
                },
            )
            .unwrap();
            assert_eq!(outcome.state, domain::structure::RunState::Partial);
            assert_eq!(outcome.job.status, "completed");
            assert!(outcome.job.partial);
            assert!(outcome.job.failed_count > 0);
            let source = DataSourceRepo::new(connection)
                .find_by_case(&active.meta.id)?
                .remove(0)
                .id;
            let (reference, content) =
                persistence_sqlite::repositories::SourceRevisionRepo::new(connection)
                    .current(&active.meta.id.0, &source.0)?;
            let capture =
                domain::structure::SourceCaptureRef::new(reference, content.acquisition_id)
                    .unwrap();
            let catalog = import_core::catalog::published_catalog_result(
                connection,
                &active.case_root,
                &capture,
                &cancel,
            )
            .unwrap();
            assert_eq!(catalog.counts.warnings, 0);
            assert_eq!(catalog.counts.failed, 0);
            assert!(outcome.job.warning_count > 0);
            let row = SourceCapabilityRepo::new(connection)
                .get(&active.meta.id.0, &source.0, "artifacts")?
                .unwrap();
            assert_eq!(row.state, "partial");
            assert!(row.result_receipt_id.is_some());
            Ok(source)
        })
        .unwrap();

    let runtime = post_import_service::PostImportRuntime {
        tasks: Arc::new(task_runtime::TaskManager::new()),
        capabilities: Arc::new(structure_run_capabilities::StructureRunCapabilityPort::ordinary()),
        events: Some(events.clone()),
    };
    events.0.lock().unwrap().clear();
    assert_eq!(
        post_import_service::enqueue_case_pending(
            &runtime,
            &mut app_services::cases::CaseWriteSession::open_existing(
                &(&active.case_root).join("app.db")
            )
            .unwrap(),
            &active.meta.id,
            &active.case_root
        )
        .unwrap(),
        0
    );
    assert!(matches!(
        post_import_service::retry_capability(
            &runtime,
            &mut app_services::cases::CaseWriteSession::open_existing(
                &(&active.case_root).join("app.db")
            )
            .unwrap(),
            &active.meta.id,
            &active.case_root,
            &source.0,
            post_import_service::ExecutableCapability::Artifacts,
        )
        .unwrap(),
        post_import_service::RetryOutcome::Accepted
    ));
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(30)) {
        result.unwrap();
    }
    assert_eq!(runtime.tasks.task_count(), 0);
    let progress = events.0.lock().unwrap();
    assert!(progress.iter().any(|event| {
        matches!(event, ApplicationEvent::StructureRunChanged(signal)
            if signal.case_id == active.meta.id.0)
    }));
    assert!(progress.iter().any(|event| {
        matches!(event, ApplicationEvent::AnalysisExtractionProgress(progress)
            if progress.data_source_id == source.0 && progress.warning_candidates > 0)
    }));
    drop(progress);

    active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let mut prepared = bound_analysis::PreparedAnalysis::new(
                connection,
                &active.case_root,
                &active.meta.id,
                &source,
            )
            .unwrap();
            let baseline = prepared.baseline().unwrap();
            let execution = analysis_service::run_bound_analysis(
                &mut prepared.input().unwrap(),
                analysis_service::AnalysisRequest {
                    baseline: &baseline,
                    categories: &["Registry"],
                    runtime: &analysis_service::AnalysisSourceReadRuntime::default(),
                    cancel: Arc::new(AtomicBool::new(false)),
                    run_id: "registry-diagnostic-replay",
                    browser_password: None,
                },
                |_| {},
            )
            .unwrap();
            assert_eq!(execution.retryable_failure_count, 0);
            assert!(execution.dto.diagnostic_counts.corrupt_inputs > 0);
            assert!(!execution.dto.warnings.is_empty());
            assert_eq!(execution.dto.checkpoint_hit_count, 1);
            let row = SourceCapabilityRepo::new(connection)
                .get(&active.meta.id.0, &source.0, "artifacts")?
                .unwrap();
            assert_eq!(row.state, "partial");
            assert!(row.error_code.is_none());
            Ok(())
        })
        .unwrap();
    assert_eq!(std::fs::read(invalid_hive).unwrap(), original);
}
