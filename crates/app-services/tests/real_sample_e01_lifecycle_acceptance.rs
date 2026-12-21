use app_services::cases as case_service;
use app_services::import::NativeProcessingProgress;
use app_services::import::StructureRunCapabilityPort;
use domain::import::{ImportPhaseProgress, IndexCacheStatus, JobCancellation, PartialResult};
use domain::source_query::DataSourceSummary;
use domain::{DataSourceId, DataSourcePlatform};
use import_core::catalog::ImportEventSink;
use import_core::catalog::ImportProfiler;
use import_core::pipeline as import_precheck;
use import_core::processing::ImportAnalysisMode;
use persistence_source::control as source_db;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use serde::Serialize;
use serde_json::{json, Value};
use source_kernel::source_db::ActiveCase;
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, UNIX_EPOCH},
};

#[path = "support/real_sample_analysis_diagnostic.rs"]
mod analysis_diagnostic;
#[path = "support/real_sample_case_lifecycle.rs"]
mod case_lifecycle;
#[path = "support/real_sample_chromium_metadata.rs"]
mod chromium_metadata;
#[path = "support/real_sample_completion.rs"]
mod completion;
#[path = "support/real_sample_input_diagnostic.rs"]
mod input_diagnostic;
#[path = "support/real_sample_query_checks.rs"]
mod query_checks;
#[path = "support/unified_import_fixture.rs"]
mod unified_import;
#[path = "support/real_sample_warning_diagnostic.rs"]
mod warning_diagnostic;

#[test]
#[ignore = "requires explicit FORENSICS_ANALYSIS_CASE_ROOT, FORENSICS_ANALYSIS_SOURCE_ID and FORENSICS_PERF_OUTPUT"]
fn retained_source_analysis_diagnostic() {
    analysis_diagnostic::run();
}

#[test]
#[ignore = "requires explicit FORENSICS_ANALYSIS_CASE_ROOT, FORENSICS_ANALYSIS_SOURCE_ID and FORENSICS_PERF_OUTPUT"]
fn retained_source_windows_warning_repair_acceptance() {
    analysis_diagnostic::run_windows_warning_repair(&[
        "Email",
        "EventLogs",
        "ProgramExecution",
        "UserActivity",
        "Thumbnails",
        "ResourceUsage",
    ]);
}

#[test]
#[ignore = "requires explicit FORENSICS_ANALYSIS_CASE_ROOT, FORENSICS_ANALYSIS_SOURCE_ID and FORENSICS_PERF_OUTPUT"]
fn retained_source_windows_email_repair_acceptance() {
    analysis_diagnostic::run_windows_warning_repair(&["Email"]);
}

#[test]
#[ignore = "requires explicit FORENSICS_ANALYSIS_CASE_ROOT, FORENSICS_ANALYSIS_SOURCE_ID and FORENSICS_PERF_OUTPUT"]
fn retained_source_registry_metadata() {
    analysis_diagnostic::dump_registry_metadata();
}

#[test]
#[ignore = "requires explicit FORENSICS_ANALYSIS_CASE_ROOT, FORENSICS_ANALYSIS_SOURCE_ID and FORENSICS_PERF_OUTPUT"]
fn retained_source_chromium_metadata() {
    chromium_metadata::run();
}

#[test]
#[ignore = "requires explicit FORENSICS_ANALYSIS_CASE_ROOT, FORENSICS_ANALYSIS_SOURCE_ID and FORENSICS_PERF_OUTPUT"]
fn retained_source_input_diagnostic() {
    input_diagnostic::run();
}

#[test]
#[ignore = "requires explicit FORENSICS_ANALYSIS_CASE_ROOT, FORENSICS_ANALYSIS_SOURCE_ID, FORENSICS_PERF_OUTPUT and FORENSICS_DIAGNOSTIC_PATHS"]
fn retained_source_warning_diagnostic() {
    warning_diagnostic::run();
}

#[test]
#[ignore = "requires explicit FORENSICS_PERF_WINDOWS_E01 and FORENSICS_PERF_OUTPUT"]
fn windows_real_sample_performance_acceptance() {
    run_sample("FORENSICS_PERF_WINDOWS_E01", DataSourcePlatform::Windows);
}

#[test]
#[ignore = "requires explicit FORENSICS_PERF_WINDOWS_E01 and FORENSICS_PERF_OUTPUT on a workstation"]
fn windows_workstation_lifecycle() {
    use source_kernel::resources::{
        configure_process_profile, default_cpu_budget, start_resource_pressure_monitor,
        ResourceProfile,
    };
    let policy = configure_process_profile(ResourceProfile::Workstation).unwrap();
    let _pressure = start_resource_pressure_monitor().unwrap();
    let workers = default_cpu_budget();
    eprintln!(
        "REAL_SAMPLE_POLICY profile={} workers={workers} rootBytes={} residentTargetBytes={}",
        policy.profile.as_str(),
        policy.root_bytes,
        policy.resident_target_bytes
    );
    run_with_workers(
        "FORENSICS_PERF_WINDOWS_E01",
        DataSourcePlatform::Windows,
        workers,
    );
}

#[test]
#[ignore = "requires explicit FORENSICS_PERF_LINUX_E01 and FORENSICS_PERF_OUTPUT"]
fn linux_real_sample_performance_acceptance() {
    run_sample("FORENSICS_PERF_LINUX_E01", DataSourcePlatform::Linux);
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct InputMetadata {
    path: PathBuf,
    bytes: u64,
    modified_unix_ns: u128,
    read_only: bool,
}

fn input_metadata(path: &Path) -> Vec<InputMetadata> {
    let plan = image_e01::E01Reader::open(path)
        .unwrap()
        .open_plan()
        .unwrap();
    plan.segment_paths()
        .into_iter()
        .map(|path| {
            let metadata = fs::metadata(&path).unwrap();
            InputMetadata {
                path,
                bytes: metadata.len(),
                modified_unix_ns: metadata
                    .modified()
                    .unwrap()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                read_only: metadata.permissions().readonly(),
            }
        })
        .collect()
}

fn output_directory(platform: DataSourcePlatform) -> PathBuf {
    let root = PathBuf::from(
        std::env::var_os("FORENSICS_PERF_OUTPUT").expect("set FORENSICS_PERF_OUTPUT"),
    );
    fs::create_dir_all(&root).unwrap();
    let root = fs::canonicalize(root).unwrap();
    for variable in ["TEMP", "TMP"] {
        let configured =
            PathBuf::from(std::env::var_os(variable).expect("set TEMP and TMP under output root"));
        assert!(
            fs::canonicalize(configured).unwrap().starts_with(&root),
            "{variable} must be inside FORENSICS_PERF_OUTPUT"
        );
    }
    let run = root.join(format!(
        "{}-{}",
        platform.as_storage_str(),
        uuid::Uuid::new_v4()
    ));
    fs::create_dir(&run).unwrap();
    run
}

fn write_report(path: &Path, value: &Value) {
    let mut value = value.clone();
    let object = value.as_object_mut().unwrap();
    object.insert(
        "buildProfile".to_owned(),
        json!(if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }),
    );
    object.insert("isDebug".to_owned(), json!(cfg!(debug_assertions)));
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .unwrap();
    serde_json::to_writer_pretty(file, &value).unwrap();
}

fn run_sample(variable: &str, platform: DataSourcePlatform) {
    run_with_workers(variable, platform, 2);
}

fn run_with_workers(variable: &str, platform: DataSourcePlatform, workers: usize) {
    if std::env::var_os("FORENSICS_PROFILE_TRACE").is_some() {
        tracing_subscriber::fmt()
            .with_env_filter(
                "error,import_core::import_pipeline::fjall_projection=info,meow_import_postprocess=trace",
            )
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .init();
    }
    let fixture = fs::canonicalize(PathBuf::from(
        std::env::var_os(variable).expect("set explicit E01 fixture"),
    ))
    .unwrap();
    assert!(fixture.is_file());
    let output = output_directory(platform);
    let before = input_metadata(&fixture);
    write_report(
        &output.join("input.json"),
        &json!({"fixture":before, "identity":"metadata-only"}),
    );
    let case_start = Instant::now();
    let active =
        case_service::create_case(&output.join("cases"), "real-sample-performance", None).unwrap();
    let case_create_ms = case_start.elapsed().as_millis();
    write_report(
        &output.join("case-location.json"),
        &json!({"caseRoot":active.case_root, "caseId":active.meta.id.0}),
    );
    eprintln!("REAL_SAMPLE_CASE {}", active.case_root.display());

    let profiler = ImportProfiler::with_output_directory(output.join("profile"))
        .expect("create persistent import profile");
    let sink = Arc::new(ProgressSink::default());
    let memory = RssSampler::start();
    let started = Instant::now();
    let imported = run_import(&active, &fixture, platform, &profiler, &sink, workers);
    let import_elapsed_ms = started.elapsed().as_millis();
    let import_memory = memory.finish();
    let after_import = input_metadata(&fixture);
    write_report(
        &output.join("import.json"),
        &json!({
            "schemaVersion":1, "platform":platform.as_storage_str(), "elapsedMs":import_elapsed_ms,
            "resourceProfile":source_kernel::resources::process_resource_policy().profile.as_str(),
            "maxImportWorkers":workers, "maxAnalysisWorkers":workers,
            "memory":import_memory, "profile":profiler.report(), "phaseEvents":sink.report(),
            "inputMetadataUnchanged":before == after_import,
            "inputBefore":before, "inputAfter":after_import,
            "outcome":imported.as_ref().map(|(_, summary)| summary).map_err(|error| error.to_string())
        }),
    );
    let (source_id, summary) =
        imported.expect("real source import failed; case and import report retained");
    let sections = sink.analysis_report();
    let warning_candidates = sections
        .iter()
        .map(|section| section.warning_candidates)
        .sum::<u64>();
    let analysis = json!({
        "mode":"native-platform-analysis",
        "elapsedMs":sink.analysis_elapsed_ms(),
        "measurementScope":"native analysis callback window",
        "sections":sections,
        "warningCandidates":warning_candidates,
        "warningScope":"managed-artifact-candidate-warnings"
    });
    write_report(&output.join("analysis.json"), &analysis);
    let timeline_status_start = Instant::now();
    let timeline_build = active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            app_services::analysis::get_timeline_projection_status(
                connection,
                &active.case_root,
                &active.meta.id,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap();
    let timeline_json = transport::proto_json::to_value(
        "meow.timeline.projection.v1.TimelineProjectionStatus",
        &transport::timeline::projection(timeline_build),
    )
    .unwrap();
    write_report(&output.join("timeline-build.json"), &timeline_json);
    let timeline_status_ms = timeline_status_start.elapsed().as_millis();
    let query_start = Instant::now();
    let queries = active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            Ok(query_checks::run(
                connection,
                &active.case_root,
                &active.meta.id,
                &source_id,
            ))
        })
        .unwrap();
    let query_ms = query_start.elapsed().as_millis();
    let after = input_metadata(&fixture);
    let required_passed = summary["sourceCount"].as_u64().unwrap() > 0
        && summary["state"] == "ready"
        && summary["platform"] == platform.as_storage_str()
        && summary["failedCount"] == summary["completion"]["corruptInputs"]
        && before == after_import
        && before == after
        && queries["allRequiredPassed"] == true
        && queries["timeline"]["total"].as_u64().unwrap_or(0) > 0
        && queries["artifacts"]["total"].as_u64().unwrap_or(0) > 0;
    let status = if !required_passed {
        "failed"
    } else if summary["warningCount"].as_u64().unwrap() > 0
        || summary["skippedCount"].as_u64().unwrap() > 0
        || warning_candidates > 0
    {
        "passedWithWarnings"
    } else {
        "passed"
    };
    let report = json!({
        "schemaVersion":1, "status":status, "caseRoot":active.case_root, "sourceId":source_id.0,
        "platform":platform.as_storage_str(), "import":summary, "analysis":analysis,
        "queries":queries, "inputMetadataUnchanged":before == after,
        "timelineBuild":timeline_json,
        "phaseElapsedMs":{"caseCreate":case_create_ms,"timelineStatus":timeline_status_ms,"query":query_ms},
        "observationLimits":["Input metadata equality does not replace a full evidence digest", "RSS is a sampled observation"]
    });
    let report_path = output.join("acceptance.json");
    write_report(&report_path, &report);
    eprintln!("REAL_SAMPLE_ACCEPTANCE {}", report_path.display());
    assert_eq!(
        before, after_import,
        "evidence metadata changed during import"
    );
    assert_eq!(before, after, "evidence metadata changed during acceptance");
    assert!(summary["sourceCount"].as_u64().unwrap() > 0);
    assert_eq!(summary["state"], "ready");
    assert_eq!(summary["platform"], platform.as_storage_str());
    assert_eq!(
        summary["failedCount"], summary["completion"]["corruptInputs"],
        "unaccounted analysis failures; report retained"
    );
    assert_eq!(
        report["queries"]["allRequiredPassed"], true,
        "query acceptance failed; report retained"
    );
    assert!(
        report["queries"]["timeline"]["total"].as_u64().unwrap_or(0) > 0,
        "timeline must contain real evidence events"
    );
    assert!(
        report["queries"]["artifacts"]["total"]
            .as_u64()
            .unwrap_or(0)
            > 0,
        "artifact extraction must produce real records"
    );
    let lifecycle = case_lifecycle::run(active, &source_id, &output, &queries);
    write_report(&output.join("lifecycle.json"), &lifecycle);
    assert_eq!(before, input_metadata(&fixture));
}

fn run_import(
    active: &ActiveCase,
    fixture: &Path,
    platform: DataSourcePlatform,
    profiler: &ImportProfiler,
    sink: &Arc<ProgressSink>,
    workers: usize,
) -> persistence_sqlite::DbResult<(DataSourceId, Value)> {
    active.with_write(|connection| -> persistence_sqlite::DbResult<_> {
        let job = JobRepo::new(connection).create(&active.meta.id.0, "real sample acceptance")?;
        let config = import_precheck::prepare_import_source_config_from_path(fixture.to_str().unwrap(), platform)
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
        let cancel = Arc::new(AtomicBool::new(false));
        let capabilities = StructureRunCapabilityPort::ordinary()
            .with_import_events(sink.clone())
            .with_processing_progress(sink.clone())
            .with_import_profiler(profiler.clone());
        let imported = unified_import::execute_terminal(
            connection, &active.meta.id, &active.case_root, config, &job,
            unified_import::ImportSettings {
                cancel: &cancel,
                max_import_workers: Some(workers), max_analysis_workers: Some(workers),
                analysis_mode: ImportAnalysisMode::MetadataOnly,
                capabilities: &capabilities,
            },
        )?;
        let current = persistence_sqlite::repositories::StructureRunRepo::new(connection)
            .get(&imported.owner.key).unwrap().unwrap();
        let completion = completion::require_confirmed_completion(connection, &active.case_root, &current);
        let counts = imported.job;
        let sources = DataSourceRepo::new(connection).find_by_case(&active.meta.id)?;
        let selected = case_lifecycle::select_source(connection, &active.case_root, &active.meta.id);
        let source = sources.iter().find(|source| source.id == selected).unwrap();
        let storage = DataSourceRepo::new(connection).find_storage(&source.id)?.unwrap();
        let source_conn = persistence_source::SourceReadSession::open_registered(connection, &active.case_root, &source.id)?;
        let owner = persistence_source::control::source_id(&source_conn)?.unwrap();
        assert_eq!(owner, source.id.0, "source storage owner mismatch");
        let source_path = source_db::source_db_path(&active.case_root, &source.id);
        assert!(source_path.starts_with(active.case_root.join("sources")));
        Ok((source.id.clone(), json!({
            "sourceCount":sources.len(), "state":storage.import_state, "platform":storage.platform,
            "sourceOwner":owner, "sourceDatabase":source_path, "warningCount":counts.warning_count,
            "skippedCount":counts.skipped_count, "failedCount":counts.failed_count,
            "workersRequested":workers, "analysisMode":"metadataOnly", "deferLinuxArtifacts":false,
            "completion":completion
        })))
    })
}

#[derive(Default)]
struct ProgressSink {
    last: Mutex<Option<Instant>>,
    phases: Mutex<BTreeMap<String, Value>>,
    analysis: Mutex<BTreeMap<String, domain::analysis_query::AnalysisExtractionProgressDto>>,
    analysis_window: Mutex<Option<(Instant, Instant)>>,
}

impl ProgressSink {
    fn emit(&self, value: Value) {
        let mut last = self.last.lock().unwrap();
        if last.is_none_or(|instant| instant.elapsed() >= Duration::from_secs(2)) {
            eprintln!("REAL_SAMPLE_PROGRESS {value}");
            *last = Some(Instant::now());
        }
    }

    fn report(&self) -> Vec<Value> {
        self.phases.lock().unwrap().values().cloned().collect()
    }

    fn analysis_report(&self) -> Vec<domain::analysis_query::AnalysisExtractionProgressDto> {
        self.analysis.lock().unwrap().values().cloned().collect()
    }

    fn analysis_elapsed_ms(&self) -> Option<u128> {
        self.analysis_window
            .lock()
            .unwrap()
            .as_ref()
            .map(|(start, end)| end.duration_since(*start).as_millis())
    }
}

impl ImportEventSink for ProgressSink {
    fn job_progress(&self, _: &str, progress: u32, _: &str) {
        self.emit(json!({"phase":"import","percent":progress}));
    }

    fn partition_progress(&self, _: &str, _: &str, completed: u32, total: u32, percent: u32) {
        self.emit(
            json!({"phase":"partition","completed":completed,"total":total,"percent":percent}),
        );
    }

    fn data_source_imported(&self, _: &str, _: &DataSourceSummary, _: &str) {
        self.emit(json!({"phase":"sourceReady"}));
    }

    fn import_phase_progress(&self, progress: &ImportPhaseProgress) {
        let value = json!({"phase":progress.phase,"state":progress.state,"percent":progress.percent,
            "rows":progress.metrics.rows_processed,"bytes":progress.metrics.bytes_processed,
            "elapsedMs":progress.metrics.elapsed_ms,"warnings":progress.metrics.warnings,
            "skipped":progress.metrics.skipped,"failed":progress.metrics.failed});
        self.phases.lock().unwrap().insert(
            serde_json::to_string(&progress.phase).unwrap(),
            value.clone(),
        );
        self.emit(value);
    }

    fn import_partial_result(&self, progress: &PartialResult) {
        self.emit(json!({"phase":"partialReady","records":progress.ready_count}));
    }

    fn cache_index_status(&self, _: &IndexCacheStatus) {}

    fn job_cancellation(&self, _: &JobCancellation) {}
}

impl NativeProcessingProgress for ProgressSink {
    fn run_changed(&self, signal: &domain::structure_query::RunSignal) {
        self.emit(json!({"phase":"structureRun", "caseId":signal.case_id, "runId":signal.run_id, "sequence":signal.sequence}));
    }

    fn analysis(&self, progress: domain::analysis_query::AnalysisExtractionProgressDto) {
        let now = Instant::now();
        let mut window = self.analysis_window.lock().unwrap();
        let (start, _) = window.get_or_insert((now, now));
        *window = Some((*start, now));
        drop(window);
        self.emit(json!({"phase":"analysis", "progress":progress}));
        self.analysis
            .lock()
            .unwrap()
            .insert(progress.category.clone(), progress);
    }

    fn timeline(
        &self,
        case_id: &str,
        source_id: &str,
        work: domain::import::TimelineWork,
        done: u64,
        total: Option<u64>,
    ) {
        let work = match work {
            domain::import::TimelineWork::TimelineIdentity => "timelineIdentity",
            domain::import::TimelineWork::TimelineWorkspace => "timelineWorkspace",
            domain::import::TimelineWork::TimelineEvents => "timelineEvents",
            domain::import::TimelineWork::TimelineGraphPrepare => "timelineGraphPrepare",
            domain::import::TimelineWork::TimelineGraph => "timelineGraph",
        };
        self.emit(json!({
            "phase":"timeline", "caseId":case_id, "sourceId":source_id,
            "work":work, "completed":done, "total":total,
        }));
    }
}

struct RssSampler {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<u64>>,
    start_mib: u64,
}

impl RssSampler {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let start_mib = source_kernel::resources::current_rss_mb();
        let worker = thread::spawn(move || {
            let mut peak = start_mib;
            while !worker_stop.load(Ordering::Acquire) {
                peak = peak.max(source_kernel::resources::current_rss_mb());
                thread::sleep(Duration::from_millis(2));
            }
            peak.max(source_kernel::resources::current_rss_mb())
        });
        Self {
            stop,
            worker: Some(worker),
            start_mib,
        }
    }

    fn finish(mut self) -> Value {
        let end_mib = source_kernel::resources::current_rss_mb();
        self.stop.store(true, Ordering::Release);
        let peak = self.worker.take().unwrap().join().unwrap();
        json!({"rssAtStartMiB":self.start_mib,"rssAtEndMiB":end_mib,"sampledPeakRssMiB":peak.max(end_mib),
            "peakDeltaMiB":peak.max(end_mib).saturating_sub(self.start_mib),"sampleIntervalMs":2,
            "processLifetimePeakRssMiB":source_kernel::resources::peak_rss_mb()})
    }
}

impl Drop for RssSampler {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}
