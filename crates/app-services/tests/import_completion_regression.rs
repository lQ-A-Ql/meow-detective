#[path = "support/unified_import_fixture.rs"]
mod unified_import;

use app_services::{case_service, structure_run_capabilities::StructureRunCapabilityPort};
use domain::import::{ImportPhaseProgress, IndexCacheStatus, JobCancellation, PartialResult};
use domain::source_query::DataSourceSummary;
use domain::{structure::RunState, DataSourcePlatform};
use import_core::native_catalog_service::{ImportEventSink, ImportProfiler};
use import_core::{import_analysis::ImportAnalysisMode, import_precheck};
use persistence_sqlite::repositories::{job_repo::JobRepo, notebook_repo::StepFilters};
use std::{
    fs,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
};
use structure_runtime::{
    structure_import_service::{submit_structure_import, StructureImportRequest},
    structure_run_service::{execute_structure_run, StructureRunExecution},
};

struct CancelAtFinalization {
    token: Arc<AtomicBool>,
    ready: AtomicUsize,
}

struct FailJournalAtFinalization {
    journal: std::path::PathBuf,
    failed: AtomicBool,
    ready: AtomicUsize,
}

impl ImportEventSink for FailJournalAtFinalization {
    fn job_progress(&self, _: &str, _: u32, detail: &str) {
        if detail == "Finalizing..." && !self.failed.swap(true, Ordering::AcqRel) {
            fs::rename(&self.journal, self.journal.with_extension("retained")).unwrap();
            fs::write(&self.journal, b"journal directory is no longer writable").unwrap();
        }
    }
    fn data_source_imported(&self, _: &str, _: &DataSourceSummary, _: &str) {
        self.ready.fetch_add(1, Ordering::AcqRel);
    }
    fn partition_progress(&self, _: &str, _: &str, _: u32, _: u32, _: u32) {}
    fn import_phase_progress(&self, _: &ImportPhaseProgress) {}
    fn import_partial_result(&self, _: &PartialResult) {}
    fn cache_index_status(&self, _: &IndexCacheStatus) {}
    fn job_cancellation(&self, _: &JobCancellation) {}
}

impl ImportEventSink for CancelAtFinalization {
    fn job_progress(&self, _: &str, _: u32, _: &str) {}
    fn data_source_imported(&self, _: &str, _: &DataSourceSummary, _: &str) {
        self.ready.fetch_add(1, Ordering::AcqRel);
    }
    fn partition_progress(&self, _: &str, _: &str, _: u32, _: u32, _: u32) {}
    fn import_phase_progress(&self, progress: &ImportPhaseProgress) {
        if progress.phase == domain::import::ImportPhase::Finalize
            && progress.state == domain::import::ImportPhaseState::Completed
        {
            self.token.store(true, Ordering::Release);
        }
    }
    fn import_partial_result(&self, _: &PartialResult) {}
    fn cache_index_status(&self, _: &IndexCacheStatus) {}
    fn job_cancellation(&self, _: &JobCancellation) {}
}

#[test]
fn finalization_cancellation_retains_cancelled_outcome_and_no_ready_event() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../output/repair-2026-11-13/import");
    fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::tempdir_in(scratch).unwrap();
    let evidence = root.path().join("evidence");
    fs::create_dir(&evidence).unwrap();
    fs::write(
        evidence.join("notes.txt"),
        b"physical logical-directory sample",
    )
    .unwrap();
    let active =
        case_service::create_case(&root.path().join("cases"), "cancel-post-ready", None).unwrap();
    let token = Arc::new(AtomicBool::new(false));
    let sink = Arc::new(CancelAtFinalization {
        token: token.clone(),
        ready: AtomicUsize::new(0),
    });
    let profiler = ImportProfiler::with_output_directory(root.path().join("profile")).unwrap();
    let capabilities = StructureRunCapabilityPort::ordinary()
        .with_import_events(sink.clone())
        .with_import_profiler(profiler.clone());
    active
        .with_conn(|connection| {
            let job = JobRepo::new(connection)
                .create(&active.meta.id.0, "Import")
                .unwrap();
            JobRepo::new(connection).start(&job).unwrap();
            let config = import_precheck::prepare_import_source_config(
                &evidence.to_string_lossy(),
                DataSourcePlatform::Windows,
                None,
            )
            .unwrap();
            let result = unified_import::execute_terminal(
                connection,
                &active.meta.id,
                &active.case_root,
                config,
                &job,
                unified_import::ImportSettings {
                    cancel: &token,
                    max_import_workers: Some(1),
                    max_analysis_workers: Some(1),
                    analysis_mode: ImportAnalysisMode::MetadataOnly,
                    capabilities: &capabilities,
                },
            )
            .unwrap();
            assert_eq!(result.state, RunState::Cancelled);
            let reader = persistence_sqlite::CaseReadSession::open(&active.db_path()).unwrap();
            let steps = persistence_sqlite::notebook::list_steps(
                &reader,
                &active.meta.id.0,
                &StepFilters::default(),
            )
            .unwrap();
            assert_eq!(steps.len(), 1);
            assert_eq!(steps[0].success, Some(false));
            assert_eq!(steps[0].error_code.as_deref(), Some("CANCELLED"));
            let (source_state, operation_state): (String, String) = connection.query_row(
                "SELECT import_state, state FROM data_sources
                 JOIN storage_operations ON storage_operations.source_id=data_sources.id",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(source_state, "cancelled");
            assert_eq!(operation_state, "cancelled");
            let capabilities = persistence_sqlite::repositories::source_capability_repo::SourceCapabilityRepo::new(connection)
                .list_for_case(&active.meta.id.0)?;
            for capability in capabilities.iter().filter(|row| {
                matches!(row.capability.as_str(), "timeline" | "artifacts")
            }) {
                assert_eq!(capability.state, "cancelled");
            }
            Ok(())
        })
        .unwrap();
    assert!(token.load(Ordering::Acquire));
    assert_eq!(sink.ready.load(Ordering::Acquire), 0);
    let report = profiler.report();
    for phase in [
        domain::import::benchmark::ImportBenchmarkPhase::PostReady,
        domain::import::benchmark::ImportBenchmarkPhase::Workflow,
    ] {
        assert_eq!(
            report
                .samples
                .iter()
                .find(|sample| sample.phase == phase)
                .unwrap()
                .state,
            domain::import::benchmark::ImportBenchmarkState::Cancelled
        );
    }
}

#[test]
fn finalization_journal_failure_prevents_ready_and_successful_outcome() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../output/repair-2026-11-13/import");
    fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::tempdir_in(scratch).unwrap();
    let evidence = root.path().join("evidence");
    fs::create_dir(&evidence).unwrap();
    fs::write(
        evidence.join("notes.txt"),
        b"physical journal failure input",
    )
    .unwrap();
    let active =
        case_service::create_case(&root.path().join("cases"), "failed-journal", None).unwrap();
    let token = Arc::new(AtomicBool::new(false));
    let output = root.path().join("profile");
    let profiler = ImportProfiler::with_output_directory(&output).unwrap();
    let sink = Arc::new(FailJournalAtFinalization {
        journal: fs::read_dir(&output)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path(),
        failed: AtomicBool::new(false),
        ready: AtomicUsize::new(0),
    });
    let capabilities = StructureRunCapabilityPort::ordinary()
        .with_import_events(sink.clone())
        .with_import_profiler(profiler.clone());
    active
        .with_conn(|connection| {
            let job = JobRepo::new(connection)
                .create(&active.meta.id.0, "Import")
                .unwrap();
            JobRepo::new(connection).start(&job).unwrap();
            let config = import_precheck::prepare_import_source_config(
                &evidence.to_string_lossy(),
                DataSourcePlatform::Windows,
                None,
            )
            .unwrap();
            let run = submit_structure_import(StructureImportRequest {
                connection,
                case_id: &active.meta.id,
                case_root: &active.case_root,
                sources: vec![config],
                job_id: &job,
                client_request_key: job.0.as_str(),
                evidence_set: None,
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
                analysis_mode: ImportAnalysisMode::MetadataOnly,
            })
            .unwrap();
            let failure = execute_structure_run(StructureRunExecution {
                connection,
                case_root: &active.case_root,
                active_case_id: &active.meta.id,
                owner: &run.run.registration.owner,
                cancel: &token,
                capabilities: &capabilities,
            })
            .expect_err("journal I/O error must fail the import");
            let failure = transport::CommandError::from_typed_service_error(failure);
            assert_eq!(failure.category, "io");
            assert_eq!(failure.code, "IMPORT_PROFILE_OUTPUT");
            let reader = persistence_sqlite::CaseReadSession::open(&active.db_path()).unwrap();
            let steps = persistence_sqlite::notebook::list_steps(
                &reader,
                &active.meta.id.0,
                &StepFilters::default(),
            )
            .unwrap();
            assert_eq!(steps.len(), 1);
            assert_eq!(steps[0].success, Some(false));
            assert_eq!(
                steps[0].error_code.as_deref(),
                Some("IMPORT_PROFILE_OUTPUT")
            );
            Ok(())
        })
        .unwrap();
    assert!(sink.failed.load(Ordering::Acquire));
    assert_eq!(sink.ready.load(Ordering::Acquire), 0);
    assert!(profiler.output_error().is_some());
}
