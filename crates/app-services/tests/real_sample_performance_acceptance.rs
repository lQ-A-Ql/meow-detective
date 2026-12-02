use app_services::{
    active_case::ActiveCase,
    case_service,
    import_analysis::ImportAnalysisMode,
    import_pipeline::{ImportEventSink, ImportProfiler},
    import_precheck, source_db,
    structure_run_capabilities::{NativeProcessingProgress, StructureRunCapabilityPort},
};
use domain::{DataSourceId, DataSourcePlatform};
use persistence_sqlite::repositories::{datasource_repo::DataSourceRepo, job_repo::JobRepo};
use serde::Serialize;
use serde_json::{json, Value};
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
use transport::dto::{
    DataSourceSummaryDto, ImportPhaseProgressDto, IndexCacheStatusDto, JobCancellationDto,
    PartialResultDto,
};

#[path = "support/real_sample_analysis_diagnostic.rs"]
mod analysis_diagnostic;
#[path = "support/real_sample_chromium_metadata.rs"]
mod chromium_metadata;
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
    if std::env::var_os("FORENSICS_PROFILE_TRACE").is_some() {
        tracing_subscriber::fmt()
            .with_env_filter("error,import_core::import_pipeline::fjall_projection=info")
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
    let active =
        case_service::create_case(&output.join("cases"), "real-sample-performance", None).unwrap();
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
    let imported = run_import(&active, &fixture, platform, &profiler, &sink);
    let import_elapsed_ms = started.elapsed().as_millis();
    let import_memory = memory.finish();
    let after_import = input_metadata(&fixture);
    write_report(
        &output.join("import.json"),
        &json!({
            "schemaVersion":1, "platform":platform.as_storage_str(), "elapsedMs":import_elapsed_ms,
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
    let timeline_build = active
        .with_conn(|connection| {
            app_services::timeline_service::get_timeline_projection_status(
                connection,
                &active.case_root,
                &active.meta.id,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap();
    write_report(
        &output.join("timeline-build.json"),
        &serde_json::to_value(&timeline_build).unwrap(),
    );
    let queries = active
        .with_conn(|connection| {
            Ok(query_checks::run(
                connection,
                &active.case_root,
                &active.meta.id,
                &source_id,
            ))
        })
        .unwrap();
    let after = input_metadata(&fixture);
    let task_progress = sink.task_report();
    let expected_task_state = if summary["warningCount"].as_u64().unwrap() > 0
        || summary["skippedCount"].as_u64().unwrap() > 0
        || summary["failedCount"].as_u64().unwrap() > 0
    {
        "partial"
    } else {
        "completed"
    };
    let task_passed = task_progress["last"]["state"] == expected_task_state
        && task_progress["monotonicViolations"] == 0
        && (import_elapsed_ms < 4000 || task_progress["heartbeats"].as_u64().unwrap_or(0) > 0);
    let required_passed = summary["sourceCount"] == 1
        && summary["state"] == "ready"
        && summary["platform"] == platform.as_storage_str()
        && summary["failedCount"] == 0
        && before == after_import
        && before == after
        && queries["allRequiredPassed"] == true
        && queries["timeline"]["total"].as_u64().unwrap_or(0) > 0
        && queries["artifacts"]["total"].as_u64().unwrap_or(0) > 0
        && task_passed;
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
        "timelineBuild":timeline_build, "taskProgress":task_progress,
        "managedTaskProgress":*sink.managed_tasks.lock().unwrap(),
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
    assert_eq!(summary["sourceCount"], 1);
    assert_eq!(summary["state"], "ready");
    assert_eq!(summary["platform"], platform.as_storage_str());
    assert_eq!(
        summary["failedCount"], 0,
        "analysis failures; report retained"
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
    assert_eq!(report["taskProgress"]["last"]["state"], expected_task_state);
    assert_eq!(report["taskProgress"]["monotonicViolations"], 0);
    if import_elapsed_ms >= 4000 {
        assert!(report["taskProgress"]["heartbeats"].as_u64().unwrap() > 0);
    }
}

fn run_import(
    active: &ActiveCase,
    fixture: &Path,
    platform: DataSourcePlatform,
    profiler: &ImportProfiler,
    sink: &Arc<ProgressSink>,
) -> persistence_sqlite::DbResult<(DataSourceId, Value)> {
    active.with_conn(|connection| {
        let job = JobRepo::new(connection).create(&active.meta.id.0, "real sample acceptance")?;
        let config = import_precheck::prepare_import_source_config_from_path(fixture.to_str().unwrap(), platform)
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
        let cancel = Arc::new(AtomicBool::new(false));
        let capabilities = StructureRunCapabilityPort::ordinary()
            .with_import_events(sink.clone())
            .with_processing_progress(sink.clone())
            .with_import_profiler(profiler.clone());
        let outcome = unified_import::execute_terminal(
            connection, &active.meta.id, &active.case_root, config, &job,
            unified_import::ImportSettings {
                cancel: &cancel,
                max_import_workers: Some(2), max_analysis_workers: Some(2),
                analysis_mode: ImportAnalysisMode::MetadataOnly,
                capabilities: &capabilities,
            },
        )?;
        let counts = outcome.job;
        let sources = DataSourceRepo::new(connection).find_by_case(&active.meta.id)?;
        let source = sources.first().expect("import must register a source");
        let storage = DataSourceRepo::new(connection).find_storage(&source.id)?.unwrap();
        let source_conn = source_db::open_registered_source_db_read_only(connection, &active.case_root, &source.id)?;
        let owner = persistence_source::detail::source_id(&source_conn)?.unwrap();
        assert_eq!(owner, source.id.0, "source storage owner mismatch");
        let source_path = source_db::source_db_path(&active.case_root, &source.id);
        assert!(source_path.starts_with(active.case_root.join("sources")));
        Ok((source.id.clone(), json!({
            "sourceCount":sources.len(), "state":storage.import_state, "platform":storage.platform,
            "sourceOwner":owner, "sourceDatabase":source_path, "warningCount":counts.warning_count,
            "skippedCount":counts.skipped_count, "failedCount":counts.failed_count,
            "workersRequested":2, "analysisMode":"metadataOnly", "deferLinuxArtifacts":false
        })))
    })
}

#[derive(Default)]
struct ProgressSink {
    last: Mutex<Option<Instant>>,
    phases: Mutex<BTreeMap<String, Value>>,
    analysis: Mutex<BTreeMap<String, transport::dto::AnalysisExtractionProgressDto>>,
    analysis_window: Mutex<Option<(Instant, Instant)>>,
    managed_tasks: Mutex<BTreeMap<String, transport::dto::TaskProgressDto>>,
    tasks: Mutex<TaskAudit>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskAudit {
    events: u64,
    heartbeats: u64,
    monotonic_violations: u64,
    estimates: u64,
    last: Option<transport::dto::TaskProgressDto>,
}

impl ProgressSink {
    fn task_report(&self) -> Value {
        serde_json::to_value(&*self.tasks.lock().unwrap()).unwrap()
    }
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

    fn analysis_report(&self) -> Vec<transport::dto::AnalysisExtractionProgressDto> {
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
    fn task_progress(&self, progress: &transport::dto::TaskProgressDto) {
        self.managed_tasks
            .lock()
            .unwrap()
            .insert(progress.job_id.clone(), progress.clone());
        let mut audit = self.tasks.lock().unwrap();
        audit.events += 1;
        audit.heartbeats += u64::from(progress.heartbeat);
        audit.estimates += u64::from(progress.eta_seconds.is_some());
        if let Some(previous) = &audit.last {
            if progress.seq <= previous.seq {
                return;
            }
            if progress.progress < previous.progress {
                audit.monotonic_violations += 1;
            }
        }
        audit.last = Some(progress.clone());
        self.emit(json!({"phase":"weightedTask", "percent":progress.progress,
            "stage":progress.stage, "work":progress.work, "completed":progress.completed_units, "total":progress.total_units,
            "heartbeat":progress.heartbeat, "seq":progress.seq, "etaSeconds":progress.eta_seconds}));
    }
    fn job_progress(&self, _: &str, progress: u32, _: &str) {
        self.emit(json!({"phase":"import","percent":progress}));
    }

    fn partition_progress(&self, _: &str, _: &str, completed: u32, total: u32, percent: u32) {
        self.emit(
            json!({"phase":"partition","completed":completed,"total":total,"percent":percent}),
        );
    }

    fn data_source_imported(&self, _: &str, _: &DataSourceSummaryDto, _: &str) {
        self.emit(json!({"phase":"sourceReady"}));
    }

    fn import_phase_progress(&self, progress: &ImportPhaseProgressDto) {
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

    fn import_partial_result(&self, progress: &PartialResultDto) {
        self.emit(json!({"phase":"partialReady","records":progress.ready_count}));
    }

    fn cache_index_status(&self, _: &IndexCacheStatusDto) {}

    fn job_cancellation(&self, _: &JobCancellationDto) {}
}

impl NativeProcessingProgress for ProgressSink {
    fn run_changed(&self, signal: &transport::dto::StructureRunSignalDto) {
        self.emit(json!({"phase":"structureRun", "signal":signal}));
    }

    fn analysis(&self, progress: transport::dto::AnalysisExtractionProgressDto) {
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
        work: transport::dto::TaskProgressWorkDto,
        done: u64,
        total: Option<u64>,
    ) {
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
        let start_mib = app_services::runtime_resources::current_rss_mb();
        let worker = thread::spawn(move || {
            let mut peak = start_mib;
            while !worker_stop.load(Ordering::Acquire) {
                peak = peak.max(app_services::runtime_resources::current_rss_mb());
                thread::sleep(Duration::from_millis(2));
            }
            peak.max(app_services::runtime_resources::current_rss_mb())
        });
        Self {
            stop,
            worker: Some(worker),
            start_mib,
        }
    }

    fn finish(mut self) -> Value {
        let end_mib = app_services::runtime_resources::current_rss_mb();
        self.stop.store(true, Ordering::Release);
        let peak = self.worker.take().unwrap().join().unwrap();
        json!({"rssAtStartMiB":self.start_mib,"rssAtEndMiB":end_mib,"sampledPeakRssMiB":peak.max(end_mib),
            "peakDeltaMiB":peak.max(end_mib).saturating_sub(self.start_mib),"sampleIntervalMs":2,
            "processLifetimePeakRssMiB":app_services::runtime_resources::peak_rss_mb()})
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
