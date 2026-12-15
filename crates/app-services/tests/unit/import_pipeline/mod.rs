use import_core::native_catalog_service::{
    cache_statuses_from_profile, format_partition_record_root_name, format_partition_root_name,
    import_phase_progress_from_profile, job_cancellation_dto, partial_results_from_profile,
    ImportEventSink,
};
use import_core::{import_analysis, import_precheck};
crate::native_source_test_support!();
use crate::{case_service, search_service};
use chrono::{DateTime, TimeZone, Utc};
use domain::import::{ImportPhaseProgress, IndexCacheStatus, JobCancellation, PartialResult};
use domain::source_query::DataSourceSummary;
use persistence_source::repositories::{artifact_repo::ArtifactRepo, timeline_repo::TimelineRepo};
use persistence_source::store::{FileEntryRecord, ScanDirection};
use persistence_sqlite::repositories::job_repo::JobRepo;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use structure_runtime::{
    structure_import_service::{
        publish_import_outcome, submit_structure_import, StructureImportRequest,
    },
    structure_run_service::{execute_structure_run, StructureRunExecution},
};
use tempfile::TempDir;

fn import_config_for_path(path: &std::path::Path) -> import_precheck::ImportSourceConfig {
    import_precheck::prepare_import_source_config_from_path(
        &path.to_string_lossy(),
        domain::DataSourcePlatform::Windows,
    )
    .expect("test import source should be valid")
}

fn import_workspace() -> TempDir {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/import-pipeline");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn single_imported_data_source_id(
    conn: &rusqlite::Connection,
    case_id: &domain::CaseId,
) -> persistence_sqlite::DbResult<domain::DataSourceId> {
    conn.query_row(
        "SELECT id FROM data_sources WHERE case_id = ?1 ORDER BY imported_at DESC LIMIT 1",
        [&case_id.0],
        |row| row.get::<_, String>(0).map(domain::DataSourceId),
    )
    .map_err(Into::into)
}

fn read_native_catalog(
    source: &persistence_source::runtime::ReadOnlySourceStorageHandle,
    source_id: &str,
) -> persistence_sqlite::DbResult<Vec<FileEntryRecord>> {
    let snapshot = source.snapshot();
    let mut cursor = None;
    let mut records = Vec::new();
    loop {
        let page = source
            .catalog_list_all(
                &snapshot,
                source_id,
                cursor.as_deref(),
                ScanDirection::Forward,
                512,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
        records.extend(page.records);
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(records);
        }
    }
}

fn filetime(dt: DateTime<Utc>) -> u64 {
    ((dt.timestamp() + 11_644_473_600) as u64 * 10_000_000)
        + (dt.timestamp_subsec_nanos() as u64 / 100)
}

fn assert_partial_result(
    result: &domain::import::PartialResult,
    kind: domain::import::PartialResultKind,
    scope_id: &str,
    ready_count: u64,
    total_estimate: Option<u64>,
    query_key: &str,
    freshness: domain::import::ResultFreshness,
) {
    assert_eq!(result.kind, kind);
    assert_eq!(result.scope_id, scope_id);
    assert_eq!(result.ready_count, ready_count);
    assert_eq!(result.total_estimate, total_estimate);
    assert_eq!(result.query_key, query_key);
    assert_eq!(result.freshness, freshness);
}

fn assert_cache_status(
    status: &domain::import::IndexCacheStatus,
    cache_key: &str,
    state: &str,
    indexed_count: u64,
    total_count: Option<u64>,
) {
    assert_eq!(status.cache_key, cache_key);
    assert_eq!(status.state, state);
    assert_eq!(status.indexed_count, indexed_count);
    assert_eq!(status.total_count, total_count);
    assert!(chrono::DateTime::parse_from_rfc3339(&status.updated_at).is_ok());
}

#[derive(Default)]
struct RecordingImportEventSink {
    events: Mutex<Vec<String>>,
    analysis: Mutex<Vec<domain::analysis_query::AnalysisExtractionProgressDto>>,
    timeline: Mutex<Vec<TimelineUpdate>>,
    signals: Mutex<Vec<domain::structure_query::RunSignal>>,
    cancel_on_attach: Option<Arc<AtomicBool>>,
}

struct TimelineUpdate {
    case_id: String,
    source_id: String,
    work: domain::import::TimelineWork,
    done: u64,
    total: Option<u64>,
}

impl RecordingImportEventSink {
    fn record(&self, event: impl Into<String>) {
        self.events.lock().unwrap().push(event.into());
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

impl ImportEventSink for RecordingImportEventSink {
    fn job_progress(&self, _job_id: &str, progress: u32, detail: &str) {
        if detail.starts_with("analysis-audit:") {
            eprintln!("[import-profile] {progress}% {detail}");
        }
        self.record(format!("job:{progress}:{detail}"));
    }

    fn partition_progress(
        &self,
        _job_id: &str,
        _current_partition: &str,
        _completed: u32,
        _total: u32,
        _partition_pct: u32,
    ) {
        self.record("partition");
    }

    fn data_source_imported(&self, case_id: &str, data_source: &DataSourceSummary, job_id: &str) {
        self.record(format!("data-source:{case_id}:{}:{job_id}", data_source.id));
    }

    fn import_phase_progress(&self, progress: &ImportPhaseProgress) {
        if progress.phase == domain::import::ImportPhase::Attach
            && progress.state == domain::import::ImportPhaseState::Running
        {
            if let Some(cancel) = &self.cancel_on_attach {
                cancel.store(true, std::sync::atomic::Ordering::Release);
            }
        }
        eprintln!("[import-profile] {}% {}", progress.percent, progress.detail);
        self.record(format!(
            "phase:{:?}:{:?}:{}:{}",
            progress.phase, progress.state, progress.job_id, progress.percent
        ));
    }

    fn import_partial_result(&self, result: &PartialResult) {
        self.record(format!("partial:{}", result.scope_id));
    }

    fn cache_index_status(&self, status: &IndexCacheStatus) {
        self.record(format!("cache:{}", status.cache_key));
    }

    fn job_cancellation(&self, cancellation: &JobCancellation) {
        self.record(format!("cancel:{}", cancellation.job_id));
    }
}

impl crate::structure_run_capabilities::NativeProcessingProgress for RecordingImportEventSink {
    fn run_changed(&self, signal: &domain::structure_query::RunSignal) {
        self.signals.lock().unwrap().push(signal.clone());
    }

    fn analysis(&self, progress: domain::analysis_query::AnalysisExtractionProgressDto) {
        self.analysis.lock().unwrap().push(progress);
    }

    fn timeline(
        &self,
        case_id: &str,
        source_id: &str,
        work: domain::import::TimelineWork,
        done: u64,
        total: Option<u64>,
    ) {
        self.timeline.lock().unwrap().push(TimelineUpdate {
            case_id: case_id.into(),
            source_id: source_id.into(),
            work,
            done,
            total,
        });
    }
}

#[test]
fn partition_root_names_reject_misleading_filesystem_names() {
    let candidate = evidence_access::datasource_service::ImageFilesystemCandidate {
        partition_index: Some(3),
        partition_name: Some("System Volume Information".to_string()),
        kind: evidence_access::datasource_service::ImageFilesystemKind::Ntfs,
        offset: 2048,
        length: None,
        source: evidence_access::datasource_service::ImageFilesystemSource::GptPartition,
        lvm_identity: None,
    };
    assert_eq!(format_partition_root_name(&candidate), "Partition 3 (NTFS)");

    let root_candidate = evidence_access::datasource_service::ImageFilesystemCandidate {
        partition_name: Some("\\".to_string()),
        ..candidate.clone()
    };
    assert_eq!(
        format_partition_root_name(&root_candidate),
        "Partition 3 (NTFS)"
    );

    let record = evidence_access::datasource_service::PartitionRecord {
        index: 3,
        name: "/".to_string(),
        kind_label: "NTFS".to_string(),
        type_guid: None,
        gpt_partition_uuid: None,
        filesystem_uuid: None,
        offset: 2048,
        length: 4096,
        status: evidence_access::datasource_service::PartitionStatus::Supported,
        filesystem: Some(evidence_access::datasource_service::ImageFilesystemKind::Ntfs),
        lvm_identity: None,
    };
    assert_eq!(
        format_partition_record_root_name(&record),
        "Partition 3 (NTFS)"
    );

    let display_record = evidence_access::datasource_service::PartitionRecord {
        name: "Partition 3 (NTFS)".to_string(),
        ..record
    };
    assert_eq!(
        format_partition_record_root_name(&display_record),
        "Partition 3 (NTFS)"
    );
}

#[test]
fn partition_root_names_preserve_meaningful_names() {
    let candidate = evidence_access::datasource_service::ImageFilesystemCandidate {
        partition_index: Some(4),
        partition_name: Some("Evidence Volume".to_string()),
        kind: evidence_access::datasource_service::ImageFilesystemKind::Ntfs,
        offset: 4096,
        length: None,
        source: evidence_access::datasource_service::ImageFilesystemSource::GptPartition,
        lvm_identity: None,
    };

    assert_eq!(
        format_partition_root_name(&candidate),
        "Partition 4 (NTFS) - Evidence Volume"
    );
}

fn prefetch_fixture(exe_name: &str, run_count: u32, last_run: DateTime<Utc>) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&0x1Eu32.to_le_bytes());
    data.extend_from_slice(b"SCCA");
    data.extend_from_slice(&0x11u32.to_le_bytes());
    data.extend_from_slice(&0x0000A000u32.to_le_bytes());

    let mut name_buf = vec![0u8; 60];
    for (index, ch) in exe_name.encode_utf16().enumerate() {
        let offset = index * 2;
        if offset + 1 < name_buf.len() {
            name_buf[offset] = (ch & 0xFF) as u8;
            name_buf[offset + 1] = (ch >> 8) as u8;
        }
    }
    data.extend_from_slice(&name_buf);
    data.extend_from_slice(&0xDEADBEEFu32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());

    let mut file_info = vec![0u8; 212];
    file_info[0..4].copy_from_slice(&0x128u32.to_le_bytes());
    file_info[8..12].copy_from_slice(&0x128u32.to_le_bytes());
    file_info[16..20].copy_from_slice(&0x128u32.to_le_bytes());
    file_info[24..28].copy_from_slice(&0x128u32.to_le_bytes());
    file_info[44..52].copy_from_slice(&filetime(last_run).to_le_bytes());
    file_info[116..120].copy_from_slice(&run_count.to_le_bytes());
    file_info[120..124].copy_from_slice(&1u32.to_le_bytes());
    file_info[124..128].copy_from_slice(&3u32.to_le_bytes());
    file_info[128..132].copy_from_slice(&0x128u32.to_le_bytes());
    data.extend_from_slice(&file_info);

    data.resize(4096, 0);
    data
}

#[test]
fn import_profile_progress_maps_enumeration_metrics_to_typed_dto() {
    let dto = import_phase_progress_from_profile(
        &domain::JobId("job-1".to_string()),
        &domain::CaseId("case-1".to_string()),
        Some(&domain::DataSourceId("ds-1".to_string())),
        60,
        "Enumeration complete: phase=enumeration elapsedMs=125 rows=12 rowsPerSec=96 dataMb=3 mbPerSec=24 workers=4 rssMb=512",
        false,
    );

    assert_eq!(dto.job_id, "job-1");
    assert_eq!(dto.case_id, "case-1");
    assert_eq!(dto.data_source_id.as_deref(), Some("ds-1"));
    assert_eq!(dto.phase, domain::import::ImportPhase::Enumerate);
    assert_eq!(dto.state, domain::import::ImportPhaseState::Completed);
    assert_eq!(dto.percent, 60);
    assert_eq!(dto.metrics.elapsed_ms, Some(125));
    assert_eq!(dto.metrics.rss_mb, 512);
    assert_eq!(dto.metrics.workers, 4);
    assert_eq!(dto.metrics.rows_processed, 12);
    assert_eq!(dto.metrics.rows_per_sec, Some(96.0));
    assert_eq!(dto.metrics.bytes_processed, 3 * 1024 * 1024);
    assert_eq!(dto.metrics.mb_per_sec, Some(24.0));
    assert!(dto.partial_results.is_empty());
    assert!(dto.cancellable);
    assert!(!dto.cancel_requested);
}

#[test]
fn enum_merge_progress_exposes_ready_file_results() {
    let dto = import_phase_progress_from_profile(
        &domain::JobId("job-files".to_string()),
        &domain::CaseId("case-files".to_string()),
        Some(&domain::DataSourceId("ds-files".to_string())),
        70,
        "File catalog ready: phase=enum-merge rows=9 files=6 dirs=3 warnings=0 rssMb=128",
        false,
    );

    assert_eq!(dto.phase, domain::import::ImportPhase::MergeEnumeration);
    assert_eq!(dto.state, domain::import::ImportPhaseState::Completed);
    assert_eq!(dto.partial_results.len(), 2);
    assert_partial_result(
        &dto.partial_results[0],
        domain::import::PartialResultKind::FileRows,
        "ds-files",
        9,
        Some(9),
        "files:rows:ds-files",
        domain::import::ResultFreshness::Ready,
    );
    assert_partial_result(
        &dto.partial_results[1],
        domain::import::PartialResultKind::FileTree,
        "ds-files",
        9,
        Some(9),
        "files:tree:ds-files",
        domain::import::ResultFreshness::Ready,
    );
}

#[test]
fn analysis_progress_exposes_partial_search_index_result() {
    let dto = import_phase_progress_from_profile(
        &domain::JobId("job-search".to_string()),
        &domain::CaseId("case-search".to_string()),
        Some(&domain::DataSourceId("ds-search".to_string())),
        75,
        "Analysis heartbeat: phase=analysis scheduling=running memory=ok rssMb=256 workerBudget=4 queuedTasks=2 pendingTasks=5 processed=5/10 indexed=4 activeWorkers=2",
        false,
    );

    assert_eq!(dto.partial_results.len(), 1);
    assert_partial_result(
        &dto.partial_results[0],
        domain::import::PartialResultKind::SearchIndex,
        "ds-search",
        4,
        Some(10),
        "search:index:ds-search",
        domain::import::ResultFreshness::Partial,
    );
}

#[test]
fn scheduling_profiles_expose_worker_budget_and_deferred_states() {
    let queued = import_phase_progress_from_profile(
        &domain::JobId("job-schedule".to_string()),
        &domain::CaseId("case-schedule".to_string()),
        Some(&domain::DataSourceId("ds-schedule".to_string())),
        72,
        "Analysis staging: phase=analysis-start scheduling=queued mode=budgetedContent workers=3 workerBudget=3 activeWorkers=0 queuedTasks=0 pendingTasks=42 queueBound=768 content=enabled text=enabled contentDeferred=false textDeferred=false rssMb=128",
        false,
    );

    assert_eq!(queued.phase, domain::import::ImportPhase::Analyze);
    assert_eq!(queued.state, domain::import::ImportPhaseState::Running);
    assert_eq!(queued.metrics.workers, 3);
    assert_eq!(queued.metrics.rows_total, Some(42));
    assert!(queued.detail.contains("scheduling=queued"));
    assert!(queued.detail.contains("workerBudget=3"));
    assert!(queued.detail.contains("pendingTasks=42"));

    let deferred = import_phase_progress_from_profile(
        &domain::JobId("job-deferred".to_string()),
        &domain::CaseId("case-deferred".to_string()),
        Some(&domain::DataSourceId("ds-deferred".to_string())),
        84,
        "Post-import skipped: phase=post-import-skip scheduling=deferred workerBudget=2 activeWorkers=0 queuedTasks=0 pendingTasks=0 timeline=deferred content=disabled text=disabled contentDeferred=true textDeferred=true",
        false,
    );

    assert_eq!(deferred.phase, domain::import::ImportPhase::Finalize);
    assert_eq!(deferred.state, domain::import::ImportPhaseState::Skipped);
    assert_eq!(deferred.metrics.workers, 2);
    assert!(deferred.detail.contains("scheduling=deferred"));
    assert!(deferred.detail.contains("contentDeferred=true"));
    assert!(deferred.detail.contains("textDeferred=true"));
    assert_eq!(deferred.partial_results.len(), 3);
    assert!(deferred
        .partial_results
        .iter()
        .all(|result| result.freshness == domain::import::ResultFreshness::Deferred));
}

#[test]
fn scheduling_profiles_expose_throttled_and_draining_states() {
    let throttled = import_phase_progress_from_profile(
        &domain::JobId("job-throttle".to_string()),
        &domain::CaseId("case-throttle".to_string()),
        Some(&domain::DataSourceId("ds-throttle".to_string())),
        75,
        "Analysis heartbeat: phase=analysis scheduling=throttled memory=soft-limit rssMb=4096 softLimitMb=4096 hardLimitMb=6144 workerBudget=4 queuedTasks=100 pendingTasks=25 processed=75/100 indexed=20 activeWorkers=4",
        false,
    );

    assert_eq!(throttled.phase, domain::import::ImportPhase::Analyze);
    assert_eq!(throttled.state, domain::import::ImportPhaseState::Running);
    assert_eq!(throttled.metrics.workers, 4);
    assert_eq!(throttled.metrics.rows_processed, 75);
    assert_eq!(throttled.metrics.rows_total, Some(100));
    assert!(throttled.detail.contains("scheduling=throttled"));
    assert!(throttled.detail.contains("memory=soft-limit"));

    let draining = import_phase_progress_from_profile(
        &domain::JobId("job-drain".to_string()),
        &domain::CaseId("case-drain".to_string()),
        Some(&domain::DataSourceId("ds-drain".to_string())),
        75,
        "Analysis memory hard limit exceeded: phase=analysis scheduling=draining rssMb=6144 hardLimitMb=6144 workerBudget=4 queuedTasks=100 pendingTasks=25 processed=75 activeWorkers=4",
        true,
    );

    assert_eq!(draining.phase, domain::import::ImportPhase::Analyze);
    assert_eq!(draining.state, domain::import::ImportPhaseState::Cancelling);
    assert_eq!(draining.metrics.workers, 4);
    assert!(draining.cancel_requested);
    assert!(draining.detail.contains("scheduling=draining"));
}

#[test]
fn post_import_profiles_expose_deferred_ready_stale_and_invalidated_results() {
    let skipped = partial_results_from_profile(
        Some(&domain::DataSourceId("ds-deferred".to_string())),
        "Post-import skipped: phase=post-import-skip timeline=deferred content=disabled text=disabled",
    );
    assert_eq!(skipped.len(), 3);
    assert_partial_result(
        &skipped[0],
        domain::import::PartialResultKind::TimelineEvents,
        "ds-deferred",
        0,
        None,
        "timeline:events:ds-deferred",
        domain::import::ResultFreshness::Deferred,
    );
    assert_partial_result(
        &skipped[1],
        domain::import::PartialResultKind::ArtifactFamily,
        "ds-deferred",
        0,
        None,
        "artifacts:family:ds-deferred",
        domain::import::ResultFreshness::Deferred,
    );
    assert_partial_result(
        &skipped[2],
        domain::import::PartialResultKind::SearchIndex,
        "ds-deferred",
        0,
        None,
        "search:index:ds-deferred",
        domain::import::ResultFreshness::Deferred,
    );

    let ready = partial_results_from_profile(
        Some(&domain::DataSourceId("ds-ready".to_string())),
        "Post-import complete: phase=post-import elapsedMs=42 timeline=8 artifacts=2 indexed=5 rssMb=128",
    );
    assert_partial_result(
        &ready[0],
        domain::import::PartialResultKind::TimelineEvents,
        "ds-ready",
        8,
        Some(8),
        "timeline:events:ds-ready",
        domain::import::ResultFreshness::Ready,
    );
    assert_partial_result(
        &ready[1],
        domain::import::PartialResultKind::ArtifactFamily,
        "ds-ready",
        2,
        Some(2),
        "artifacts:family:ds-ready",
        domain::import::ResultFreshness::Ready,
    );
    assert_partial_result(
        &ready[2],
        domain::import::PartialResultKind::SearchIndex,
        "ds-ready",
        5,
        Some(5),
        "search:index:ds-ready",
        domain::import::ResultFreshness::Ready,
    );

    let stale = partial_results_from_profile(
        Some(&domain::DataSourceId("ds-stale".to_string())),
        "Analysis staging already merged; skipping analysis resume.",
    );
    assert_partial_result(
        &stale[2],
        domain::import::PartialResultKind::SearchIndex,
        "ds-stale",
        0,
        None,
        "search:index:ds-stale",
        domain::import::ResultFreshness::Stale,
    );

    let invalidated = partial_results_from_profile(
        Some(&domain::DataSourceId("ds-invalidated".to_string())),
        "Analysis staging layout changed; reinitializing unfinished worker DBs: previousWorkers=[0] currentWorkers=[0, 1]",
    );
    assert_partial_result(
        &invalidated[2],
        domain::import::PartialResultKind::SearchIndex,
        "ds-invalidated",
        0,
        None,
        "search:index:ds-invalidated",
        domain::import::ResultFreshness::Invalidated,
    );
}

#[test]
fn cache_status_profiles_expose_warming_ready_deferred_reused_stale_and_invalidated_states() {
    let warming = cache_statuses_from_profile(
        Some(&domain::DataSourceId("ds-warming".to_string())),
        "Analysis heartbeat: phase=analysis scheduling=running memory=ok processed=4/10 indexed=3 activeWorkers=2",
    );
    assert_eq!(warming.len(), 3);
    assert_cache_status(
        &warming[2],
        "search:index:ds-warming",
        "warming",
        3,
        Some(10),
    );

    let ready = cache_statuses_from_profile(
        Some(&domain::DataSourceId("ds-ready".to_string())),
        "Post-import complete: phase=post-import elapsedMs=42 timeline=8 artifacts=2 indexed=5 rssMb=128",
    );
    assert_cache_status(&ready[0], "timeline:events:ds-ready", "ready", 8, Some(8));
    assert_cache_status(&ready[1], "artifacts:family:ds-ready", "ready", 2, Some(2));
    assert_cache_status(&ready[2], "search:index:ds-ready", "ready", 5, Some(5));

    let deferred = cache_statuses_from_profile(
        Some(&domain::DataSourceId("ds-deferred".to_string())),
        "Post-import skipped: phase=post-import-skip scheduling=deferred timeline=deferred content=disabled text=disabled",
    );
    assert!(deferred
        .iter()
        .all(|status| status.state == "deferred" && status.total_count.is_none()));

    let reused = cache_statuses_from_profile(
        Some(&domain::DataSourceId("ds-reused".to_string())),
        "Analysis staging already merged; skipping analysis resume.",
    );
    assert!(reused.iter().all(|status| status.state == "reused"));

    let stale = cache_statuses_from_profile(
        Some(&domain::DataSourceId("ds-stale".to_string())),
        "Merging analysis staging DBs...",
    );
    assert!(stale.iter().all(|status| status.state == "stale"));

    let invalidated = cache_statuses_from_profile(
        Some(&domain::DataSourceId("ds-invalidated".to_string())),
        "Analysis staging layout changed; reinitializing unfinished worker DBs: previousWorkers=[0] currentWorkers=[0, 1]",
    );
    assert!(invalidated
        .iter()
        .all(|status| status.state == "invalidated"));
}

#[test]
fn import_profile_progress_maps_analysis_and_cancel_state() {
    let dto = import_phase_progress_from_profile(
        &domain::JobId("job-2".to_string()),
        &domain::CaseId("case-2".to_string()),
        None,
        75,
        "Analysis heartbeat: phase=analysis memory=ok rssMb=256 softLimitMb=1536 hardLimitMb=3072 queuedTasks=2 processed=5/10 indexed=4 activeWorkers=2",
        true,
    );

    assert_eq!(dto.data_source_id, None);
    assert_eq!(dto.phase, domain::import::ImportPhase::Analyze);
    assert_eq!(dto.state, domain::import::ImportPhaseState::Cancelling);
    assert_eq!(dto.metrics.rss_mb, 256);
    assert_eq!(dto.metrics.workers, 2);
    assert_eq!(dto.metrics.rows_processed, 5);
    assert_eq!(dto.metrics.rows_total, Some(10));
    assert!(dto.cancel_requested);
}

#[test]
fn import_profile_progress_serializes_as_phase_progress_payload() {
    let dto = import_phase_progress_from_profile(
        &domain::JobId("job-3".to_string()),
        &domain::CaseId("case-3".to_string()),
        Some(&domain::DataSourceId("ds-3".to_string())),
        99,
        "Import profile complete: phase=total elapsedMs=1000 rssMb=128",
        false,
    );
    let value = serde_json::to_value(dto).expect("serialize typed import progress");

    assert_eq!(value["phase"], "finalize");
    assert_eq!(value["state"], "completed");
    assert_eq!(value["percent"], 99);
    assert_eq!(value["cancellable"], false);
    assert_eq!(value["metrics"]["elapsedMs"], 1000);
    assert!(value.get("progress").is_none());
    assert!(value.get("job_id").is_none());
}

#[test]
fn job_cancellation_dto_maps_requested_and_draining_states() {
    let requested = job_cancellation_dto(
        "job-cancel-1",
        domain::import::CancellationState::Requested,
        false,
        "Cancel requested by user",
    );
    assert_eq!(requested.job_id, "job-cancel-1");
    assert_eq!(
        requested.state,
        domain::import::CancellationState::Requested
    );
    assert!(!requested.safe_to_close);
    assert!(requested.requested_at.is_some());
    assert!(requested.acknowledged_at.is_none());

    let draining = job_cancellation_dto(
        "job-cancel-1",
        domain::import::CancellationState::Draining,
        false,
        "Cancellation acknowledged; draining workers",
    );
    assert_eq!(draining.state, domain::import::CancellationState::Draining);
    assert!(!draining.safe_to_close);
    assert!(draining.requested_at.is_some());
    assert!(draining.acknowledged_at.is_some());
}

#[test]
fn cancellation_after_attach_marks_job_cancelling_without_failure() {
    let tmp = import_workspace();
    let evidence_dir = tmp.path().join("evidence-cancel");
    std::fs::create_dir_all(&evidence_dir).unwrap();
    std::fs::write(evidence_dir.join("notes.txt"), "cancel seam").unwrap();

    let active = case_service::create_case(
        &tmp.path().join("cases"),
        "cancel-after-attach",
        Some("tester"),
    )
    .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let events = Arc::new(RecordingImportEventSink {
        cancel_on_attach: Some(cancel.clone()),
        ..Default::default()
    });

    active
        .with_conn(|conn| {
            let job_id = JobRepo::new(conn)
                .create(&active.meta.id.0, "Import cancel")
                .unwrap();
            let created = submit_structure_import(StructureImportRequest {
                connection: conn,
                case_root: &active.case_root,
                case_id: &active.meta.id,
                job_id: &job_id,
                client_request_key: job_id.0.as_str(),
                sources: vec![import_config_for_path(&evidence_dir)],
                evidence_set: None,
                max_import_workers: None,
                max_analysis_workers: None,
                analysis_mode: import_analysis::ImportAnalysisMode::MetadataOnly,
            })
            .unwrap();
            let capabilities =
                crate::structure_run_capabilities::StructureRunCapabilityPort::ordinary()
                    .with_import_events(events.clone());
            let state = execute_structure_run(StructureRunExecution {
                connection: conn,
                case_root: &active.case_root,
                active_case_id: &active.meta.id,
                owner: &created.run.registration.owner,
                cancel: &cancel,
                capabilities: &capabilities,
            })
            .unwrap();
            assert!(cancel.load(std::sync::atomic::Ordering::Acquire));
            assert_eq!(state, domain::structure::RunState::Cancelled);
            publish_import_outcome(
                conn,
                &active.case_root,
                &created.run.registration.owner,
                state,
            )
            .unwrap();
            let job = JobRepo::new(conn)
                .list_recent(10)
                .unwrap()
                .into_iter()
                .find(|job| job.id.0 == job_id.0)
                .unwrap();
            assert_eq!(job.status, "cancelled");
            assert_eq!(job.detail, "Import cancelled");
            assert!(!events
                .events()
                .iter()
                .any(|event| event.starts_with("data-source:")));

            Ok(())
        })
        .unwrap();
}

#[test]
fn image_import_without_supported_filesystem_retains_only_verified_probe() {
    use domain::structure::{
        CapabilityKind, RunState, StructureGoal, StructureGoalFailure, TargetFailure, TargetStatus,
    };
    use persistence_sqlite::repositories::{
        catalog_publication_repo::CatalogPublicationRepo,
        storage_control_repo::{StorageControlRepo, StorageOperationState},
        structure_run_repo::StructureRunRepo,
    };

    let tmp = import_workspace();
    let image_path = tmp.path().join("unsupported.img");
    std::fs::write(&image_path, vec![0u8; 1024 * 1024]).unwrap();
    let active = case_service::create_case(
        &tmp.path().join("cases"),
        "unsupported-image",
        Some("tester"),
    )
    .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));

    active
        .with_conn(|conn| {
            let job_id = JobRepo::new(conn)
                .create(&active.meta.id.0, "Unsupported image import")
                .unwrap();
            let created = submit_structure_import(StructureImportRequest {
                connection: conn,
                case_root: &active.case_root,
                case_id: &active.meta.id,
                job_id: &job_id,
                client_request_key: job_id.0.as_str(),
                sources: vec![import_config_for_path(&image_path)],
                evidence_set: None,
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
                analysis_mode: import_analysis::ImportAnalysisMode::MetadataOnly,
            })
            .unwrap();
            let state = execute_structure_run(StructureRunExecution {
                connection: conn,
                case_root: &active.case_root,
                active_case_id: &active.meta.id,
                owner: &created.run.registration.owner,
                cancel: &cancel,
                capabilities:
                    &crate::structure_run_capabilities::StructureRunCapabilityPort::ordinary(),
            })
            .unwrap();
            assert_eq!(state, RunState::Partial);
            let owner = &created.run.registration.owner;
            let goals = StructureRunRepo::new(conn)
                .goal_results(&owner.key, &owner.attempt_id)
                .unwrap();
            let inventory = goals
                .iter()
                .find(|result| result.goal == StructureGoal::Inventory)
                .unwrap();
            assert_eq!(inventory.status, TargetStatus::Verified);
            assert!(!inventory.evidence_ids.is_empty());
            let analysis = goals
                .iter()
                .find(|result| result.goal == StructureGoal::Analyze)
                .unwrap();
            assert_eq!(analysis.status, TargetStatus::NeedsEvidence);
            assert!(analysis.evidence_ids.is_empty());
            let failure = TargetFailure::MissingCapabilities {
                capabilities: std::collections::BTreeSet::from([CapabilityKind::Namespace]),
            };
            assert_eq!(
                analysis.error,
                Some(StructureGoalFailure::Target {
                    failure: failure.clone(),
                })
            );
            publish_import_outcome(
                conn,
                &active.case_root,
                &created.run.registration.owner,
                state,
            )
            .unwrap();
            let job = JobRepo::new(conn).find_by_id(&job_id)?.unwrap();
            assert_eq!(job.status, "completed");
            assert_eq!(job.failed_count, 1);
            assert!(job.partial);
            let data_source_id = single_imported_data_source_id(conn, &active.meta.id)?;
            assert!(CatalogPublicationRepo::new(conn)
                .find(&data_source_id)?
                .is_none());
            let storage =
                persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(conn)
                    .find_storage(&data_source_id)?
                    .expect("captured source storage");
            assert_eq!(storage.import_state, "failed");
            assert_eq!(
                storage.last_error,
                Some(
                    import_core::native_catalog_service::NativeCatalogError::TargetFailure(failure)
                        .to_string()
                )
            );
            let control = StorageControlRepo::new(conn);
            let operation = control
                .find_operation(
                    &import_core::native_catalog_service::source_import_operation_id(
                        &data_source_id,
                        &job_id,
                    ),
                )?
                .unwrap();
            assert_eq!(operation.state, StorageOperationState::Failed);
            assert!(operation.expected_batch_digest.is_none());
            assert!(operation.last_error_code.is_some());
            assert!(control
                .list_open_operations(&active.meta.id.0)?
                .iter()
                .all(|operation| {
                    operation.source_id.as_deref() != Some(data_source_id.0.as_str())
                }));
            assert!(persistence_source::runtime::open_source_read_only(
                &active.case_root,
                &data_source_id.0,
            )
            .is_err());
            Ok(())
        })
        .unwrap();
    assert_eq!(std::fs::read(image_path).unwrap(), vec![0u8; 1024 * 1024]);
}

#[test]
fn logical_import_post_pipeline_indexes_marker_and_completes_platform_artifacts() {
    let tmp = import_workspace();
    let evidence_dir = tmp.path().join("evidence");
    std::fs::create_dir_all(&evidence_dir).unwrap();

    let marker = "fw_marker_8f15d3f2c9e64b51";
    std::fs::write(
        evidence_dir.join("notes.txt"),
        format!("Forensics import marker: {marker}"),
    )
    .unwrap();
    std::fs::write(
        evidence_dir.join("CMD.EXE-DEADBEEF.pf"),
        prefetch_fixture("CMD.EXE", 3, Utc::now()),
    )
    .unwrap();

    let active =
        case_service::create_case(&tmp.path().join("cases"), "post-import", Some("tester"))
            .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));

    active
        .with_conn(|conn| {
            let job_id = JobRepo::new(conn).create(&active.meta.id.0, "Import test")?;
            let created = submit_structure_import(StructureImportRequest {
                connection: conn,
                case_root: &active.case_root,
                case_id: &active.meta.id,
                job_id: &job_id,
                client_request_key: job_id.0.as_str(),
                sources: vec![import_config_for_path(&evidence_dir)],
                evidence_set: None,
                max_import_workers: None,
                max_analysis_workers: None,
                analysis_mode: import_analysis::ImportAnalysisMode::FullContent,
            })
            .unwrap();
            let state = execute_structure_run(StructureRunExecution {
                connection: conn,
                case_root: &active.case_root,
                active_case_id: &active.meta.id,
                owner: &created.run.registration.owner,
                cancel: &cancel,
                capabilities: &crate::structure_run_capabilities::StructureRunCapabilityPort::ordinary(),
            })
            .unwrap();
            assert_eq!(state, domain::structure::RunState::Succeeded);

            let data_sources: i64 = conn.query_row(
                "SELECT COUNT(*) FROM data_sources WHERE case_id = ?1 AND kind = 'logical_directory'",
                [&active.meta.id.0],
                |row| row.get(0),
            )?;
            assert_eq!(data_sources, 1);
            let data_source_id = single_imported_data_source_id(conn, &active.meta.id)?;
            let source_conn =
                persistence_source::control::open_source_db(&active.case_root, &data_source_id)
                    .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;

            let file_entries: i64 = conn.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name = 'file_entries'",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(file_entries, 0, "app.db must not own source file entries");
            let source_file_entries = persistence_source::repositories::file_repo::FileRepo::new(&source_conn)
                .find_by_data_source(&data_source_id)?.into_iter().filter(|entry| entry.is_file()).count();
            assert_eq!(source_file_entries, 2);
            let source_detail_tables: u64 = source_conn.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('file_entries','artifacts','timeline_events')",
                [], |row| row.get(0),
            )?;
            assert_eq!(source_detail_tables,0);
            let fjall_layout = persistence_source::store::SourceBuildLayout::for_case_source(
                &active.case_root,
                &data_source_id.0,
                &job_id.0,
            )
            .expect("build Fjall source generation layout");
            assert!(!fjall_layout.build_path().exists());
            let fjall = persistence_source::runtime::open_source_read_only(
                &active.case_root,
                &data_source_id.0,
            )
            .expect("open published Fjall source generation");
            let generation = fjall
                .verify_source_generation_with_control(
                    &data_source_id.0, &std::sync::atomic::AtomicBool::new(false), |_, _| {},
                )
                .expect("published Fjall source generation is valid");
            assert_eq!(generation.projection_batch_digest.len(), 64);
            let published_root =
                persistence_source::control::source_db_path(&active.case_root, &data_source_id)
                    .parent()
                    .expect("source database path has a parent")
                    .join("source.fjall");
            let published = persistence_source::store::read_source_generation_manifest_at_path(
                &published_root,
                &data_source_id.0,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert_eq!(published.attempt_id, job_id.0);
            assert_eq!(published.projection_batch_digest.len(), 64);
            let timeline_events: i64 = conn.query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name = 'timeline_events'",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(timeline_events, 0, "app.db must not own source timeline events");
            let app_graph_nodes: i64 =
                conn.query_row("SELECT COUNT(*) FROM graph_nodes", [], |row| row.get(0))?;
            assert_eq!(app_graph_nodes, 0, "app.db must not own source-local graph");
            let source_timeline_events = persistence_source::repositories::timeline_repo::TimelineRepo::new(&source_conn).count()?;
            assert!(source_timeline_events > 0);
            let source_graph_nodes: i64 =
                source_conn.query_row("SELECT COUNT(*) FROM graph_nodes", [], |row| row.get(0))?;
            assert!(source_graph_nodes > 0, "source.db should own source-local graph");

            let index_dir = persistence_source::control::source_index_dir(&active.case_root, &data_source_id);
            let index = search::SearchIndex::open(&index_dir)
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert_eq!(
                index.document_count().map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?,
                persistence_source::repositories::file_repo::FileRepo::new(&source_conn)
                    .find_by_data_source(&data_source_id)?.len() as u64
            );
            let content_index = search::SearchIndex::open(&persistence_source::control::source_content_index_dir(&index_dir))
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let session = content_index.file_query_session(&search::FileSearchOptions { query: marker.into(), ..Default::default() })
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let content = session.rank_after(None, 10)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert_eq!(content.total_count, 1);
            let first = session.materialize(content.hits.into_iter().next().unwrap())
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert!(first.path.ends_with("notes.txt"));

            let file_search = search_service::search_files_for_case(
                conn,
                &active.case_root,
                &active.meta.id,
                &domain::file_search::SearchFilesRequest {
                    query: "notes".to_string(),
                    match_path: false,
                    entry_type: domain::file_search::SearchEntryType::Any,
                    extensions: Vec::new(),
                    data_source_ids: vec![data_source_id.0.clone()],
                    sort_key: domain::file_search::SearchSortKey::Name,
                    sort_direction: domain::file_catalog::FileSortDirection::Asc,
                    offset: 0,
                    limit: 10,
                    cursor: None,
                },
            )
            .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert_eq!(file_search.total, 1);
            assert_eq!(file_search.items[0].name, "notes.txt");
            assert!(file_search.coverage.complete);

            let metrics = case_service::get_case_metrics_for_case(
                conn,
                &active.case_root,
                &active.meta.id,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert_eq!(metrics.data_source_count, 1);
            assert!(metrics.indexed_file_count > 0);
            assert!(metrics.timeline_event_count > 0);
            assert!(metrics.artifact_count > 0);
            let artifact_repo =
                persistence_source::repositories::artifact_repo::ArtifactRepo::new(&source_conn);
            assert!(artifact_repo
                .families()?
                .iter()
                .any(|family| family == "Prefetch"));

            Ok(())
        })
        .unwrap();
}

#[test]
fn logical_import_reports_progress_through_tauri_free_sink() {
    let subscriber = tracing_subscriber::fmt().with_test_writer().finish();
    let _subscriber = tracing::subscriber::set_default(subscriber);
    let tmp = import_workspace();
    let evidence_dir = tmp.path().join("evidence-sink");
    std::fs::create_dir_all(&evidence_dir).unwrap();
    std::fs::write(evidence_dir.join("notes.txt"), "sink marker").unwrap();
    std::fs::write(
        evidence_dir.join("CMD.EXE-DEADBEEF.pf"),
        prefetch_fixture("CMD.EXE", 3, Utc::now()),
    )
    .unwrap();

    let active =
        case_service::create_case(&tmp.path().join("cases"), "sink-import", Some("tester"))
            .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let event_sink = Arc::new(RecordingImportEventSink::default());

    active
        .with_conn(|conn| {
            let job_id = JobRepo::new(conn).create(&active.meta.id.0, "Import sink")?;
            let created = structure_runtime::structure_import_service::submit_structure_import(
                structure_runtime::structure_import_service::StructureImportRequest {
                    connection: conn,
                    case_root: &active.case_root,
                    case_id: &active.meta.id,
                    job_id: &job_id,
                    client_request_key: job_id.0.as_str(),
                    sources: vec![import_config_for_path(&evidence_dir)],
                    evidence_set: None,
                    max_import_workers: None,
                    max_analysis_workers: Some(1),
                    analysis_mode: import_analysis::ImportAnalysisMode::MetadataOnly,
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let capabilities =
                crate::structure_run_capabilities::StructureRunCapabilityPort::ordinary()
                    .with_import_events(event_sink.clone())
                    .with_processing_progress(event_sink.clone());
            let state = structure_runtime::structure_run_service::execute_structure_run(
                structure_runtime::structure_run_service::StructureRunExecution {
                    connection: conn,
                    case_root: &active.case_root,
                    active_case_id: &active.meta.id,
                    owner: &created.run.registration.owner,
                    cancel: &cancel,
                    capabilities: &capabilities,
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert_eq!(state, domain::structure::RunState::Succeeded);
            let source = single_imported_data_source_id(conn, &active.meta.id)?;
            let analysis = event_sink.analysis.lock().unwrap();
            assert!(analysis.iter().all(|progress| {
                progress.case_id == active.meta.id.0
                    && progress.data_source_id == source.0
                    && progress.run_id == created.run.registration.owner.key.run_id
            }));
            let prefetch = analysis
                .iter()
                .find(|progress| {
                    progress.category == "ProgramExecution"
                        && progress.phase
                            == domain::analysis_query::AnalysisExtractionPhaseDto::Completed
                })
                .expect("actual Prefetch extraction completion");
            assert_eq!(prefetch.processed_candidates, 1);
            assert_eq!(prefetch.total_candidates, 1);
            assert_eq!(prefetch.artifact_count, 1);
            let timeline = event_sink.timeline.lock().unwrap();
            assert!(!timeline.is_empty());
            assert!(timeline.iter().all(|progress| {
                progress.case_id == active.meta.id.0 && progress.source_id == source.0
            }));
            for work in [
                domain::import::TimelineWork::TimelineIdentity,
                domain::import::TimelineWork::TimelineWorkspace,
                domain::import::TimelineWork::TimelineEvents,
                domain::import::TimelineWork::TimelineGraphPrepare,
                domain::import::TimelineWork::TimelineGraph,
            ] {
                assert!(
                    timeline.iter().any(|progress| progress.work == work),
                    "{work:?}"
                );
            }
            let source_connection =
                persistence_source::control::open_source_db(&active.case_root, &source)?;
            let actual_catalog =
                persistence_source::repositories::file_repo::FileRepo::new(&source_connection)
                    .count_by_data_source(&source)?;
            assert!(TimelineRepo::new(&source_connection).count()? > 0);
            assert!(timeline.iter().any(|progress| {
                progress.work == domain::import::TimelineWork::TimelineEvents
                    && progress.done == actual_catalog
                    && progress.total == Some(actual_catalog)
            }));
            Ok(())
        })
        .unwrap();

    let events = event_sink.events();
    assert!(
        events
            .iter()
            .any(|event| event.contains("Attaching data source")),
        "sink should receive job progress events: {events:?}"
    );
    assert!(
        events.iter().any(|event| event.starts_with("phase:")),
        "sink should receive typed phase progress events: {events:?}"
    );
    let checkpoint_index = events
        .iter()
        .position(|event| event.starts_with("phase:Checkpoint:Completed:"))
        .expect("sink should receive source checkpoint progress");
    let ready_index = events
        .iter()
        .position(|event| event.starts_with("data-source:"))
        .expect("sink should receive source readiness");
    let finalized_index = events
        .iter()
        .position(|event| event.starts_with("phase:Finalize:Completed:"))
        .expect("sink should receive actual catalog finalization");
    assert!(checkpoint_index < finalized_index && finalized_index < ready_index);
    assert!(
        checkpoint_index < ready_index,
        "source readiness must follow a successful source checkpoint: {events:?}"
    );
    assert!(
        events.iter().any(|event| event.starts_with("data-source:")),
        "sink should receive imported data-source events: {events:?}"
    );
}

#[test]
fn metadata_only_post_import_does_not_lazy_materialize_timeline() {
    let tmp = import_workspace();
    let image_path = tmp.path().join("sample.raw");
    std::fs::write(&image_path, [0u8; 4096]).unwrap();
    let active = case_service::create_case(
        &tmp.path().join("cases"),
        "raw-lazy-timeline",
        Some("tester"),
    )
    .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));

    active
        .with_conn(|conn| {
            let _job_id = JobRepo::new(conn).create(&active.meta.id.0, "Raw import seam")?;
            let data_source_id = domain::DataSourceId("raw-ds-1".to_string());
            let data_source = domain::DataSource {
                id: data_source_id.clone(),
                name: "sample.raw".to_string(),
                kind: domain::DataSourceKind::Raw,
                source_path: image_path.clone(),
                imported_at: chrono::Utc::now(),
                provenance: domain::DataSourceProvenance::unknown(),
            };
            let mut storage =
                persistence_sqlite::repositories::datasource_repo::DataSourceStorage::source_db(
                    &data_source_id.0,
                    Some("windows"),
                    None,
                );
            storage.import_state = "ready".to_string();
            persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(conn)
                .insert_with_storage(&active.meta.id, &data_source, &storage)?;
            persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(conn)
                .bind(
                    &active.meta.id.0,
                    &data_source_id.0,
                    &domain::structure::SourceRevisionContent::observed(
                        domain::structure::AcquisitionId(data_source_id.0.clone()),
                        image_path.metadata().unwrap().len(),
                        None,
                    ),
                    false,
                )?;
            let source_db_path =
                persistence_source::control::source_db_path(&active.case_root, &data_source_id);
            let source_conn =
                persistence_source::control::open_source_db(&active.case_root, &data_source_id)
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&source_conn)
                .upsert_source_local_metadata(&active.meta.id, &data_source)?;
            persistence_source::repositories::file_repo::FileRepo::new(&source_conn).insert_batch(
                &[domain::FileEntry {
                    id: domain::FileEntryId("raw-file-1".to_string()),
                    parent_id: None,
                    data_source_id: data_source_id.clone(),
                    path: "/Users/Alice/note.txt".to_string(),
                    name: "note.txt".to_string(),
                    entry_type: domain::EntryType::File,
                    size: Some(4096),
                    ext: None,
                    deleted: false,
                    hidden: false,
                    system: false,
                    encrypted: false,
                    read_only: false,
                    archive: false,
                    unix_mode: None,
                    created_at: Some(chrono::Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()),
                    modified_at: Some(chrono::Utc.with_ymd_and_hms(2026, 1, 2, 0, 0, 0).unwrap()),
                    accessed_at: Some(chrono::Utc.with_ymd_and_hms(2026, 1, 3, 0, 0, 0).unwrap()),
                    changed_at: Some(chrono::Utc.with_ymd_and_hms(2026, 1, 4, 0, 0, 0).unwrap()),
                    hash_sha256: None,
                }],
            )?;
            seal_metadata_catalog(&source_conn, &data_source_id.0, cancel.as_ref());
            drop(source_conn);
            conn.execute(
                "INSERT INTO graph_nodes
                 (id, case_id, node_type, label, summary, tags, created_at)
                 VALUES ('raw-file-1', ?1, 'file', 'SYSTEM', '', '[]', datetime('now'))",
                [&active.meta.id.0],
            )?;

            let index_dir = active.case_root.join("indexes").join("tantivy");
            let counts =
                import_analysis::run_search_index_phase(import_analysis::SearchIndexPhaseOptions {
                    scope: source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(
                        &active.case_root,
                        &persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(conn)
                            .current(&active.meta.id.0, &data_source_id.0)?
                            .0,
                    )
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?,
                    publication_lease: None,
                    case_root: active.case_root.clone(),
                    db_path: source_db_path.clone(),
                    data_source_id: data_source_id.clone(),
                    platform: domain::DataSourcePlatform::Windows,
                    index_dir: index_dir.clone(),
                    cancel_token: Arc::clone(&cancel),
                })
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;

            assert_eq!(counts.indexed_count, 1);
            assert_eq!(counts.failed_count, 0);
            assert_eq!(counts.skipped_count, 0);
            let source_conn = persistence_source::control::opening::open_existing_source_database(
                &source_db_path,
            )?;
            assert_eq!(
                persistence_source::repositories::timeline_repo::TimelineRepo::new(&source_conn)
                    .count()?,
                0
            );

            let page = crate::timeline_service::query_timeline(&source_conn, 0, 10)
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert_eq!(page.total, 0);
            assert!(page.items.is_empty());

            let first = crate::timeline_service::materialize_file_activity(
                &source_conn,
                domain::DataSourcePlatform::Windows,
                cancel.as_ref(),
            )
            .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert_eq!(first.inserted_count, 3);

            let page = crate::timeline_service::query_timeline(&source_conn, 0, 10)
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert_eq!(page.total, 3);
            assert_eq!(
                page.items
                    .iter()
                    .map(|event| event.id.as_str())
                    .collect::<std::collections::BTreeSet<_>>(),
                std::collections::BTreeSet::from([
                    "file-accessed:raw-file-1",
                    "file-created:raw-file-1",
                    "file-modified:raw-file-1",
                ])
            );

            let second = crate::timeline_service::materialize_file_activity(
                &source_conn,
                domain::DataSourcePlatform::Windows,
                cancel.as_ref(),
            )
            .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert!(second.already_projected);
            assert_eq!(second.inserted_count, 0);

            Ok(())
        })
        .unwrap();
}

fn seal_metadata_catalog(connection: &rusqlite::Connection, source_id: &str, cancel: &AtomicBool) {
    use persistence_source::store::{
        test_fixtures::{KeyPart, KeyspaceName, VersionedEnvelope},
        PersistMode,
    };
    let source = persistence_source::runtime::require_source_store(connection).unwrap();
    let key = persistence_source::store::test_fixtures::encode_key(
        "projection",
        &[KeyPart::Text(source_id.into())],
    )
    .unwrap();
    let marker = VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    let receipt = source
        .write_envelope(KeyspaceName::Meta, key, &marker, PersistMode::SyncAll)
        .unwrap();
    persistence_source::store::seal_source_generation_with_control(
        &source,
        source_id,
        "metadata-catalog",
        &hex::encode(receipt.batch_digest),
        cancel,
        |_, _| {},
    )
    .unwrap();
}

#[test]
#[ignore = "requires FORENSICS_E01_FIXTURE real E01 sample"]
fn e01_full_import() {
    let e01_path = std::env::var_os("FORENSICS_E01_FIXTURE")
        .map(std::path::PathBuf::from)
        .expect("set FORENSICS_E01_FIXTURE to run real E01 import profile test");
    assert!(
        e01_path.exists(),
        "FORENSICS_E01_FIXTURE does not exist: {}",
        e01_path.display()
    );
    let tmp = import_workspace();
    let active =
        case_service::create_case(&tmp.path().join("cases"), "regression", Some("tester")).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    eprintln!("=== E01 Full Import Regression Test ===");
    eprintln!("Source: {}", e01_path.display());
    eprintln!("Case ID: {}", active.meta.id.0);

    let t_total = std::time::Instant::now();

    active
        .with_conn(|conn| {
            let job_id = JobRepo::new(conn).create(&active.meta.id.0, "Import regression")?;
            JobRepo::new(conn).start(&job_id)?;

            eprintln!("\n[1/7] Starting import...");
            let t_import = std::time::Instant::now();
            let profile_sink = Arc::new(RecordingImportEventSink::default());
            let created = submit_structure_import(StructureImportRequest {
                connection: conn,
                case_root: &active.case_root,
                case_id: &active.meta.id,
                job_id: &job_id,
                client_request_key: job_id.0.as_str(),
                sources: vec![import_config_for_path(&e01_path)],
                evidence_set: None,
                max_import_workers: Some(4),
                max_analysis_workers: Some(4),
                analysis_mode: import_analysis::ImportAnalysisMode::MetadataOnly,
            })
            .unwrap();
            let capabilities =
                crate::structure_run_capabilities::StructureRunCapabilityPort::ordinary()
                    .with_import_events(profile_sink.clone())
                    .with_processing_progress(profile_sink.clone());
            let result = execute_structure_run(StructureRunExecution {
                connection: conn,
                case_root: &active.case_root,
                active_case_id: &active.meta.id,
                owner: &created.run.registration.owner,
                cancel: &cancel,
                capabilities: &capabilities,
            });
            match &result {
                Ok(state) => {
                    assert!(matches!(
                        state,
                        domain::structure::RunState::Succeeded | domain::structure::RunState::Partial
                    ));
                    eprintln!(
                    "  Import completed in {:.1}s: {:?}",
                    t_import.elapsed().as_secs_f64(),
                    state
                );
                }
                Err(e) => {
                    eprintln!("  Import FAILED: {:?}", e);
                    return Err(persistence_sqlite::DbError::System(format!(
                        "Import failed: {:?}",
                        e
                    )));
                }
            }

            let data_source_id = single_imported_data_source_id(conn, &active.meta.id)?;
            let source_conn =
                persistence_source::control::open_source_db(&active.case_root, &data_source_id)
                    .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            let native_source = persistence_source::runtime::open_source_read_only(
                &active.case_root,
                &data_source_id.0,
            )
            .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            let catalog = read_native_catalog(&native_source, &data_source_id.0)?;

            eprintln!("\n[2/7] Verifying file entries...");
            let file_count = catalog.len() as i64;
            eprintln!("  File entries: {}", file_count);
            assert!(file_count > 0, "Expected file entries, got 0");
            let normalized_path = |record: &FileEntryRecord| {
                record.path.replace('\\', "/").to_ascii_lowercase()
            };
            let root_system32 = catalog
                .iter()
                .filter(|record| {
                    record.entry_type == persistence_source::store::CatalogEntryType::Directory
                        && record.name.eq_ignore_ascii_case("System32")
                        && {
                            let path = normalized_path(record);
                            (path == "system32" || path.ends_with("/system32"))
                                && !path.contains("windows/system32")
                        }
                })
                .count() as i64;
            let root_windows = catalog
                .iter()
                .filter(|record| {
                    record.entry_type == persistence_source::store::CatalogEntryType::Directory
                        && record.name.eq_ignore_ascii_case("Windows")
                        && normalized_path(record).ends_with("/windows")
                })
                .count() as i64;
            let system_hives = catalog
                .iter()
                .filter(|record| {
                    matches!(
                        record.path.replace('\\', "/").to_ascii_lowercase().as_str(),
                        "windows/system32/config/system"
                            | "windows/system32/config/software"
                            | "windows/system32/winevt/logs/system.evtx"
                    )
                })
                .count() as i64;
            eprintln!(
                "  NTFS shape: root Windows={}, root System32={}, key hives/logs={}",
                root_windows, root_system32, system_hives
            );
            assert_eq!(
                root_system32, 0,
                "System32 must not be flattened under NTFS root"
            );
            assert!(
                root_windows > 0,
                "Expected Windows directory under NTFS root"
            );
            assert!(
                system_hives >= 2,
                "Expected Windows registry/event-log paths after NTFS import"
            );
            for expected in [
                "Program Files",
                "Program Files (x86)",
                "System Volume Information",
            ] {
                let count = catalog
                    .iter()
                    .filter(|record| record.name.eq_ignore_ascii_case(expected))
                    .count() as i64;
                assert!(count >= 1, "Expected modern NTFS name {expected:?}");
            }
            for dos_alias in ["PROGRA~1", "PROGRA~2", "SYSTEM~1"] {
                let count = catalog
                    .iter()
                    .filter(|record| record.name.eq_ignore_ascii_case(dos_alias))
                    .count() as i64;
                assert_eq!(count, 0, "Unexpected DOS alias {dos_alias:?}");
            }

            eprintln!("\n[3/7] Verifying import-finalized timeline...");
            let tl_count_after_import = TimelineRepo::new(&source_conn).count()?;
            assert!(
                tl_count_after_import > 0,
                "metadata-only import should finalize the narrowed Timeline projection"
            );
            let timeline_page = crate::timeline_service::query_timeline(&source_conn, 0, 10)
                .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            assert_eq!(timeline_page.total, tl_count_after_import);
            eprintln!(
                "  Timeline events after import: {}",
                tl_count_after_import
            );

            eprintln!("\n[4/7] Verifying system information analysis...");
            let header_cache =
                evidence_access::file_service::FileHeaderReadCache::new(active.meta.id.0.clone());
            let system_info =
                analysis_core::analysis_service::extract_system_info_for_case(
                    &source_conn,
                    |file_id, max_bytes| {
                        header_cache.read_file_header_by_id(&source_conn, file_id, max_bytes)
                    },
                );
            eprintln!(
                "  System info: status={:?}, computer={:?}, os={:?}, build={:?}, timezone={:?}, bootRecords={}, warnings={}",
                system_info.status,
                system_info.computer_name,
                system_info.os_version,
                system_info.build_number,
                system_info.timezone,
                system_info.boot_history.len(),
                system_info.warnings.len()
            );
            for warning in &system_info.warnings {
                eprintln!("  System info warning: {warning}");
            }
            if system_info.status == domain::analysis_query::AnalysisParseStatusDto::NotParsed
                || system_info.status == domain::analysis_query::AnalysisParseStatusDto::Unavailable
            {
                eprintln!(
                    "  System info not parsed for this sample; NTFS import is valid but artifact parsers need follow-up."
                );
            } else if system_info.status == domain::analysis_query::AnalysisParseStatusDto::Partial {
                eprintln!(
                    "  System info partially parsed; remaining parser warnings are listed above."
                );
            }

            eprintln!("\n[5/7] Verifying evidence semantic classification...");
            let evidence_summary = analysis_core::analysis_service::get_evidence_classification_summary(
                &source_conn,
                domain::DataSourcePlatform::Windows,
            )
            .map_err(|e| persistence_sqlite::DbError::System(e.to_string()))?;
            eprintln!(
                "  Evidence summary: status={:?}, categories={}, candidates={}, artifacts={}, totalSizeMb={}",
                evidence_summary.status,
                evidence_summary.totals.category_count,
                evidence_summary.totals.candidate_file_count,
                evidence_summary.totals.artifact_count,
                evidence_summary.totals.total_size / (1024 * 1024)
            );
            for category in &evidence_summary.categories {
                if category.file_count > 0 || category.artifact_count > 0 {
                    eprintln!(
                        "    {} status={:?} files={} artifacts={} sources={}",
                        category.category,
                        category.status,
                        category.file_count,
                        category.artifact_count,
                        category.sources.len()
                    );
                }
            }
            let evidence_category = |name: &str| {
                evidence_summary
                    .categories
                    .iter()
                    .find(|category| category.category == name)
                    .expect("evidence category should exist")
            };
            assert!(
                matches!(
                    evidence_category("SystemInformation").status,
                    domain::analysis_query::AnalysisParseStatusDto::CandidateFound
                        | domain::analysis_query::AnalysisParseStatusDto::Parsed
                        | domain::analysis_query::AnalysisParseStatusDto::Partial
                ),
                "SystemInformation should not be a fake empty category"
            );
            assert!(
                matches!(
                    evidence_category("EventLogs").status,
                    domain::analysis_query::AnalysisParseStatusDto::CandidateFound
                        | domain::analysis_query::AnalysisParseStatusDto::Parsed
                        | domain::analysis_query::AnalysisParseStatusDto::Partial
                ),
                "EventLogs should not be a fake empty category"
            );
            assert!(
                evidence_summary.totals.candidate_file_count > 0,
                "Expected semantic evidence candidates after NTFS import"
            );

            eprintln!("\n[6/7] Verifying optional post-import content outputs...");
            let artifact_count = ArtifactRepo::new(&source_conn).count()?;
            eprintln!("  Artifacts: {}", artifact_count);
            let ds_id: String = conn.query_row(
                "SELECT id FROM data_sources ORDER BY imported_at DESC LIMIT 1",
                [],
                |row| row.get(0),
            )?;
            assert!(!active
                .case_root
                .join("staging")
                .join(ds_id)
                .join("analysis_worker_0.db")
                .exists());

            eprintln!("\n[7/7] Verifying job status...");
            let job = JobRepo::new(conn)
                .list_recent(10)
                .unwrap()
                .into_iter()
                .find(|j| j.id.0 == job_id.0)
                .unwrap();
            eprintln!("  Job status: {}", job.status);
            assert_eq!(job.status, "running");

            let total_time = t_total.elapsed().as_secs_f64();
            eprintln!("\n=== Regression Test PASSED ===");
            eprintln!("Total time: {:.1}s", total_time);
            eprintln!(
                "Files: {}, Timeline: {}, Artifacts: {}, SystemInfo={:?}",
                file_count, tl_count_after_import, artifact_count, system_info.status
            );

            Ok(())
        })
        .unwrap();
}
