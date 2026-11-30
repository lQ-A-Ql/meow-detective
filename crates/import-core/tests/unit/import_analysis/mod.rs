use super::tier::TierStateMachine;
use super::*;
use super::{
    finalize::{prepare_analysis_staging_startup, AnalysisStartupAction},
    search_policy::{classify_text_content, text_candidate, TextCandidate},
    task_feed::{analysis_task_queue_bound, count_analysis_file_tasks, fetch_analysis_file_page},
};
use crate::staging;
use chrono::{TimeZone, Utc};
use domain::{
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourcePlatform, DataSourceProvenance,
    EntryType, FileEntry, FileEntryId,
};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::runner;
use rusqlite::{params, Connection};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;
static TEST_HOOK_LOCK: Mutex<()> = Mutex::new(());

mod search_phase;

fn setup_source_db(tmp: &TempDir) -> (PathBuf, DataSourceId) {
    std::fs::create_dir_all(tmp.path().join("artifacts").join("objects")).unwrap();
    let case_db_path = tmp.path().join("app.db");
    let case_conn = persistence_sqlite::open_or_create(&case_db_path).unwrap();
    runner::run_all(&case_conn).unwrap();
    case_conn
        .execute(
            "INSERT INTO cases (id, name, created_at, updated_at)
             VALUES ('case-1', 'case', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    let evidence_path = tmp.path().join("evidence");
    let data_source_id = DataSourceId("ds-1".to_string());
    let source = DataSource {
        id: data_source_id.clone(),
        name: "logical".into(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: evidence_path,
        imported_at: Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
        provenance: DataSourceProvenance::unknown(),
    };
    DataSourceRepo::new(&case_conn)
        .insert_with_storage(
            &CaseId("case-1".into()),
            &source,
            &persistence_sqlite::repositories::datasource_repo::DataSourceStorage::source_db(
                &data_source_id.0,
                Some("windows"),
                None,
            ),
        )
        .unwrap();
    drop(case_conn);
    let source_db_path = tmp.path().join("sources").join("ds-1").join("source.db");
    let source_conn =
        persistence_source::control::opening::open_source_database(&source_db_path, "ds-1")
            .unwrap();
    DataSourceRepo::new(&source_conn)
        .upsert_source_local_metadata(&CaseId("case-1".to_string()), &source)
        .unwrap();
    (source_db_path, data_source_id)
}

fn seal_source_fixture(db_path: &std::path::Path, source_id: &DataSourceId) {
    use persistence_source::fjall::{KeyPart, KeyspaceName, PersistMode, VersionedEnvelope};
    let connection =
        persistence_source::control::opening::open_existing_source_database(db_path).unwrap();
    let source = persistence_source::detail::open_store_for_write(&connection)
        .unwrap()
        .expect("source fixture must have a configured builder");
    let key =
        persistence_source::fjall::encode_key("projection", &[KeyPart::Text(source_id.0.clone())])
            .unwrap();
    let marker = VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{}", source_id.0),
        &source_id.0,
        1,
        source_id.0.as_bytes().to_vec(),
    );
    let receipt = source
        .write_envelope(KeyspaceName::Meta, key, &marker, PersistMode::SyncAll)
        .unwrap();
    persistence_source::fjall::seal_source_generation_with_control(
        &source,
        &source_id.0,
        "fixture",
        &hex::encode(receipt.batch_digest),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
}

#[test]
fn current_index_and_summary_phase_labels_ignore_percent_fallback() {
    for (label, expected) in [
        ("source-index", transport::dto::ImportPhaseDto::BuildIndexes),
        (
            "analysis-summary",
            transport::dto::ImportPhaseDto::MergeAnalysis,
        ),
    ] {
        let progress = crate::import_pipeline::import_phase_progress_from_profile(
            &domain::JobId("phase-job".into()),
            &CaseId("phase-case".into()),
            None,
            70,
            &format!("phase={label} state=completed elapsedMs=12"),
            false,
        );
        assert_eq!(progress.phase, expected);
        assert_eq!(progress.metrics.elapsed_ms, Some(12));
    }
}
fn insert_file_with_type(
    conn: &Connection,
    id: &str,
    ds: &DataSourceId,
    path: &str,
    entry_type: &str,
) {
    insert_file_with_options(
        conn,
        id,
        ds,
        path,
        path.rsplit('/').next().unwrap_or(path),
        if entry_type.eq_ignore_ascii_case("directory") {
            EntryType::Directory
        } else {
            EntryType::File
        },
        Some(12),
        Some("txt"),
        false,
    );
}

fn insert_file(conn: &Connection, id: &str, ds: &DataSourceId, path: &str) {
    insert_file_with_type(conn, id, ds, path, "file");
}

#[allow(clippy::too_many_arguments)]
fn insert_file_with_options(
    conn: &Connection,
    id: &str,
    ds: &DataSourceId,
    path: &str,
    name: &str,
    entry_type: EntryType,
    size: Option<u64>,
    ext: Option<&str>,
    encrypted: bool,
) {
    persistence_source::repositories::file_repo::FileRepo::new(conn)
        .insert_batch(&[FileEntry {
            id: FileEntryId(id.to_string()),
            parent_id: None,
            data_source_id: ds.clone(),
            path: path.to_string(),
            name: name.to_string(),
            entry_type,
            size,
            ext: ext.map(str::to_string),
            deleted: false,
            hidden: false,
            system: false,
            encrypted,
            read_only: false,
            archive: false,
            unix_mode: None,
            created_at: None,
            modified_at: Some(Utc.with_ymd_and_hms(2026, 1, 1, 1, 0, 0).unwrap()),
            accessed_at: None,
            changed_at: None,
            hash_sha256: None,
        }])
        .unwrap();
    if DataSourceRepo::new(conn).source_kind(ds).unwrap() == DataSourceKind::Raw {
        let partitions = evidence_access::partition_query_service::PartitionQueryRepo::new(conn)
            .find_by_data_source(&ds.0)
            .unwrap();
        let partition = partitions
            .first()
            .expect("RAW fixture filesystem partition");
        persistence_source::repositories::file_repo::FileRepo::new(conn)
            .set_partition_index_by_id(&FileEntryId(id.into()), partition.partition_index as usize)
            .unwrap();
    }
}

fn insert_staged_index_doc(conn: &Connection, file_id: &str, text: &str) {
    conn.execute(
        "INSERT OR REPLACE INTO index_docs
             (file_id, path, text, language, truncated)
             VALUES (?1, ?2, ?3, 'unknown', 0)",
        params![file_id, format!("{file_id}.txt"), text],
    )
    .unwrap();
}

fn write_exfat_text_raw_fixture(path: &std::path::Path) -> std::io::Result<()> {
    write_exfat_single_file_raw_fixture(path, "LARGE.TXT", &[b'A'; 1536])
}

fn write_exfat_single_file_raw_fixture(
    path: &std::path::Path,
    file_name: &str,
    content: &[u8],
) -> std::io::Result<()> {
    const SECTOR_SIZE: usize = 512;
    const FAT_SECTOR: usize = 24;
    const CLUSTER_HEAP_SECTOR: usize = 32;
    const CLUSTER_SIZE: usize = SECTOR_SIZE;
    const TOTAL_SECTORS: usize = 1024;

    let mut data = vec![0u8; TOTAL_SECTORS * SECTOR_SIZE];
    let file_size = content.len();
    let file_clusters = file_size.div_ceil(CLUSTER_SIZE).max(1);

    {
        let boot = &mut data[0..SECTOR_SIZE];
        boot[0..3].copy_from_slice(&[0xEB, 0x76, 0x90]);
        boot[3..11].copy_from_slice(b"EXFAT   ");
        boot[72..80].copy_from_slice(&(TOTAL_SECTORS as u64).to_le_bytes());
        boot[80..84].copy_from_slice(&(FAT_SECTOR as u32).to_le_bytes());
        boot[84..88].copy_from_slice(&1u32.to_le_bytes());
        boot[88..92].copy_from_slice(&(CLUSTER_HEAP_SECTOR as u32).to_le_bytes());
        boot[92..96].copy_from_slice(&100u32.to_le_bytes());
        boot[96..100].copy_from_slice(&2u32.to_le_bytes());
        boot[100..104].copy_from_slice(&0x12345678u32.to_le_bytes());
        boot[104..106].copy_from_slice(&0x0100u16.to_le_bytes());
        boot[108] = 9;
        boot[109] = 0;
        boot[110] = 1;
        boot[111] = 0x80;
        boot[112] = 0xFF;
        boot[510..512].copy_from_slice(&0xAA55u16.to_le_bytes());
    }
    let backup_boot = data[..SECTOR_SIZE].to_vec();
    data[12 * SECTOR_SIZE..13 * SECTOR_SIZE].copy_from_slice(&backup_boot);
    write_exfat_boot_checksum(&mut data, 0, SECTOR_SIZE);
    write_exfat_boot_checksum(&mut data, 12 * SECTOR_SIZE, SECTOR_SIZE);

    let fat_offset = FAT_SECTOR * SECTOR_SIZE;
    let fat = &mut data[fat_offset..fat_offset + SECTOR_SIZE];
    fat[0..4].copy_from_slice(&[0xF8, 0xFF, 0xFF, 0xFF]);
    fat[4..8].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    fat[8..12].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    for cluster in 3..3 + file_clusters {
        let offset = cluster * 4;
        fat[offset..offset + 4].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    }

    let root_offset = CLUSTER_HEAP_SECTOR * SECTOR_SIZE;
    let root = &mut data[root_offset..root_offset + CLUSTER_SIZE];
    let mut pos = 0usize;

    root[pos] = 0x85;
    root[pos + 1] = 0x02;
    root[pos + 4..pos + 6].copy_from_slice(&0x20u16.to_le_bytes());
    pos += 32;

    root[pos] = 0xC0;
    root[pos + 1] = 0x02;
    root[pos + 3] = file_name.encode_utf16().count() as u8;
    root[pos + 8..pos + 16].copy_from_slice(&(file_size as u64).to_le_bytes());
    root[pos + 20..pos + 24].copy_from_slice(&3u32.to_le_bytes());
    root[pos + 24..pos + 32].copy_from_slice(&(file_size as u64).to_le_bytes());
    pos += 32;

    root[pos] = 0xC1;
    for (i, ch) in file_name.encode_utf16().enumerate() {
        let offset = pos + 2 + i * 2;
        root[offset..offset + 2].copy_from_slice(&ch.to_le_bytes());
    }

    let file_offset = CLUSTER_HEAP_SECTOR * SECTOR_SIZE + CLUSTER_SIZE;
    data[file_offset..file_offset + content.len()].copy_from_slice(content);

    std::fs::write(path, data)
}

fn write_exfat_boot_checksum(data: &mut [u8], region_offset: usize, sector_size: usize) {
    let mut checksum = 0u32;
    for sector_index in 0..11usize {
        let sector_offset = region_offset + sector_index * sector_size;
        for (index, byte) in data[sector_offset..sector_offset + sector_size]
            .iter()
            .enumerate()
        {
            if sector_index == 0 && matches!(index, 106 | 107 | 112) {
                continue;
            }
            checksum = checksum.rotate_right(1).wrapping_add(u32::from(*byte));
        }
    }
    for checksum_bytes in data[region_offset + 11 * sector_size..region_offset + 12 * sector_size]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
    {
        checksum_bytes.copy_from_slice(&checksum.to_le_bytes());
    }
}

fn recycle_bin_i_file_bytes(original_path: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&24u64.to_le_bytes());
    bytes.extend_from_slice(&4096u64.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    for ch in original_path.encode_utf16() {
        bytes.extend_from_slice(&ch.to_le_bytes());
    }
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes
}

fn set_done_worker_meta(
    conn: &Connection,
    worker_count: usize,
    merged: bool,
    processed_count: u64,
) {
    staging::set_worker_meta(conn, "status", "done").unwrap();
    staging::set_worker_meta(conn, "merged", if merged { "true" } else { "false" }).unwrap();
    staging::set_worker_meta(conn, "worker_count", &worker_count.to_string()).unwrap();
    staging::set_worker_meta(conn, "processed_count", &processed_count.to_string()).unwrap();
}

fn analysis_options(
    tmp: &TempDir,
    db_path: PathBuf,
    ds_id: DataSourceId,
    mode: ImportAnalysisMode,
) -> ImportAnalysisOptions {
    seal_source_fixture(&db_path, &ds_id);
    let connection = persistence_sqlite::open_existing_source(&db_path).unwrap();
    let case_id = DataSourceRepo::new(&connection).case_id(&ds_id).unwrap();
    ImportAnalysisOptions {
        bound_readers: None,
        publication_lease: None,
        case_root: tmp.path().to_path_buf(),
        db_path,
        case_id: case_id.0,
        data_source_id: ds_id,
        platform: domain::DataSourcePlatform::Windows,
        index_dir: tmp.path().join("indexes").join("tantivy"),
        max_analysis_workers: Some(1),
        cancel_token: Arc::new(AtomicBool::new(false)),
        enable_content_extraction: mode.allows_content(),
        enable_text_indexing: mode.allows_content(),
        analysis_mode: mode,
        content_budget: content_budget_for_mode(mode),
        memory_soft_limit_mb: default_memory_soft_limit_mb(),
        memory_hard_limit_mb: default_memory_hard_limit_mb(),
        tier_state: Arc::new(Mutex::new(TierStateMachine::new())),
    }
}

fn setup_raw_source_db(
    tmp: &TempDir,
    case_id: &str,
    data_source_id: &str,
    raw_path: PathBuf,
) -> (PathBuf, DataSourceId) {
    let ds_id = DataSourceId(data_source_id.to_string());
    let case_conn = persistence_sqlite::open_or_create(&tmp.path().join("app.db")).unwrap();
    runner::run_all(&case_conn).unwrap();
    case_conn
        .execute(
            "INSERT INTO cases (id, name, created_at, updated_at)
             VALUES (?1, 'raw case', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [case_id],
        )
        .unwrap();
    std::fs::create_dir_all(tmp.path().join("artifacts").join("objects")).unwrap();
    let db_path = tmp
        .path()
        .join("sources")
        .join(data_source_id)
        .join("source.db");
    let conn = persistence_source::control::opening::open_source_database(&db_path, data_source_id)
        .unwrap();
    let source = DataSource {
        id: ds_id.clone(),
        name: "raw exfat evidence".to_string(),
        kind: DataSourceKind::Raw,
        source_path: raw_path,
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    DataSourceRepo::new(&case_conn)
        .insert_with_storage(
            &CaseId(case_id.into()),
            &source,
            &persistence_sqlite::repositories::datasource_repo::DataSourceStorage::source_db(
                &ds_id.0,
                Some("windows"),
                None,
            ),
        )
        .unwrap();
    DataSourceRepo::new(&conn)
        .upsert_source_local_metadata(&CaseId(case_id.to_string()), &source)
        .unwrap();
    let mut reader = evidence_core::RawImageReader::open(&source.source_path).unwrap();
    let probe = evidence_access::datasource_service::detect_image_filesystem(&mut reader).unwrap();
    let catalog = source_kernel::source_db::open_fjall_source_for_build(&conn, &ds_id).unwrap();
    evidence_access::partition_storage_service::replace_from_probe(
        &catalog,
        &ds_id,
        &probe.partitions,
        probe.gpt_disk_guid.as_deref(),
    )
    .unwrap();
    (db_path, ds_id)
}

fn post_import_options(
    tmp: &TempDir,
    db_path: PathBuf,
    ds_id: DataSourceId,
    mode: ImportAnalysisMode,
) -> PostImportPipelineOptions {
    seal_source_fixture(&db_path, &ds_id);
    let connection = persistence_sqlite::open_existing_source(&db_path).unwrap();
    let case_id = DataSourceRepo::new(&connection).case_id(&ds_id).unwrap();
    PostImportPipelineOptions {
        bound_readers: None,
        publication_lease: None,
        case_root: tmp.path().to_path_buf(),
        db_path,
        case_id: case_id.0,
        data_source_id: ds_id,
        platform: domain::DataSourcePlatform::Windows,
        index_dir: tmp.path().join("indexes").join("tantivy"),
        max_analysis_workers: Some(1),
        cancel_token: Arc::new(AtomicBool::new(false)),
        enable_content_extraction: mode.allows_content(),
        enable_text_indexing: mode.allows_content(),
        analysis_mode: mode,
        tier_state: Arc::new(Mutex::new(TierStateMachine::new())),
    }
}

#[test]
fn post_import_skip_uses_progress_sink_without_running_workers() {
    let tmp = TempDir::new().unwrap();
    let (db_path, data_source_id) = setup_source_db(&tmp);
    seal_source_fixture(&db_path, &data_source_id);
    let options = PostImportPipelineOptions {
        bound_readers: None,
        publication_lease: None,
        case_root: tmp.path().to_path_buf(),
        db_path,
        case_id: "case-1".to_string(),
        data_source_id,
        platform: domain::DataSourcePlatform::Windows,
        index_dir: tmp.path().join("indexes").join("tantivy"),
        max_analysis_workers: Some(1),
        cancel_token: Arc::new(AtomicBool::new(false)),
        enable_content_extraction: false,
        enable_text_indexing: false,
        analysis_mode: ImportAnalysisMode::MetadataOnly,
        tier_state: Arc::new(Mutex::new(TierStateMachine::new())),
    };
    let events = std::sync::Mutex::new(Vec::new());
    let progress = |pct: u32, detail: &str| {
        events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((pct, detail.to_string()));
    };

    let (message, counts) =
        run_post_import_pipeline_with_counts(options, Some(&progress)).expect("post import skip");

    assert_eq!(
        message,
        "Timeline: scheduled for import finalization. Artifacts: 0. Index: 0 indexed"
    );
    assert_eq!(counts, JobOutcomeCounts::default());
    let events = events.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].0, 84);
    assert!(events[0].1.contains("phase=search-index"));
    assert!(events[0].1.contains("scheduling=running"));
    assert!(events[0].1.contains("workerBudget=0"));
    assert!(events[0].1.contains("activeWorkers=0"));
    assert!(events[0].1.contains("queuedTasks=0"));
    assert!(events[0].1.contains("pendingTasks=unknown"));
    assert!(events[0].1.contains("contentDeferred=true"));
    assert!(events[0].1.contains("textDeferred=true"));
    assert_eq!(events[1].0, 92);
    assert!(events[1].1.contains("complete file metadata"));
    assert_eq!(events[2].0, 94);
    assert!(events[2].1.contains("indexed=0"));
}

#[test]
fn post_import_worker_staging_success_preserves_summary_and_counts() {
    let tmp = TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("evidence")).unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file(&conn, "f-a", &ds_id, "a.txt");
    insert_file(&conn, "f-b", &ds_id, "b.txt");
    drop(conn);
    let options = post_import_options(
        &tmp,
        db_path.clone(),
        ds_id.clone(),
        ImportAnalysisMode::MetadataOnly,
    );
    let events = std::sync::Mutex::new(Vec::new());
    let progress = |pct: u32, detail: &str| {
        events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((pct, detail.to_string()));
    };

    let (message, counts) = run_post_import_pipeline_with_counts(options, Some(&progress))
        .expect("post import success");

    assert_eq!(
        message,
        "Timeline: scheduled for import finalization. Artifacts: 0. Index: 2 indexed"
    );
    assert_eq!(counts, JobOutcomeCounts::default());
    let events = events.lock().unwrap_or_else(|e| e.into_inner());
    assert!(events
        .iter()
        .any(|(_, detail)| detail.contains("phase=search-index")
            && detail.contains("workerBudget=0")
            && detail.contains("timeline=queued")));
    assert!(events
        .iter()
        .all(|(_, detail)| !detail.contains("Analysis staging:")));
    let source_conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    assert_eq!(
        persistence_source::repositories::timeline_repo::TimelineRepo::new(&source_conn)
            .count()
            .unwrap(),
        0
    );
}

#[test]
fn post_import_cancel_failure_preserves_partial_counts() {
    let tmp = TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("evidence")).unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file(&conn, "f-a", &ds_id, "a.txt");
    drop(conn);
    let cancel = Arc::new(AtomicBool::new(true));
    let mut options = post_import_options(
        &tmp,
        db_path,
        ds_id.clone(),
        ImportAnalysisMode::MetadataOnly,
    );
    options.cancel_token = cancel;

    let error = run_post_import_pipeline_with_counts(options, None).unwrap_err();

    assert!(error.message.contains("cancelled"));
    assert_eq!(error.counts.warning_count, 1);
    assert_eq!(error.counts.skipped_count, 1);
    assert_eq!(error.counts.failed_count, 0);
    assert!(error.counts.is_partial());
}

#[test]
fn done_merged_analysis_worker_dbs_are_left_untouched() {
    let tmp = TempDir::new().unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let options = analysis_options(
        &tmp,
        db_path,
        ds_id.clone(),
        ImportAnalysisMode::MetadataOnly,
    );
    let worker_conn = staging::open_analysis_staging(tmp.path(), &ds_id.0, 0).unwrap();
    insert_staged_index_doc(&worker_conn, "already-merged", "keep me");
    set_done_worker_meta(&worker_conn, 1, true, 7);
    drop(worker_conn);

    let action = prepare_analysis_staging_startup(&options, &[0], 1, None).expect("startup plan");

    assert_eq!(action, AnalysisStartupAction::AlreadyMerged);
    let worker_conn = staging::open_analysis_staging(tmp.path(), &ds_id.0, 0).unwrap();
    let (_artifacts, _timeline, index) = staging::analysis_staging_counts(&worker_conn).unwrap();
    assert_eq!(index, 1);
    assert_eq!(
        staging::get_worker_meta(&worker_conn, "merged")
            .unwrap()
            .as_deref(),
        Some("true")
    );
    assert_eq!(
        staging::get_worker_meta(&worker_conn, "processed_count")
            .unwrap()
            .as_deref(),
        Some("7")
    );
}

#[test]
fn stale_unmerged_worker_layout_is_reinitialized_when_worker_count_changes() {
    let tmp = TempDir::new().unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let options = analysis_options(
        &tmp,
        db_path,
        ds_id.clone(),
        ImportAnalysisMode::MetadataOnly,
    );

    let worker0 = staging::open_analysis_staging(tmp.path(), &ds_id.0, 0).unwrap();
    insert_staged_index_doc(&worker0, "old-worker-0", "stale");
    set_done_worker_meta(&worker0, 2, false, 11);
    drop(worker0);

    let worker1 = staging::open_analysis_staging(tmp.path(), &ds_id.0, 1).unwrap();
    insert_staged_index_doc(&worker1, "old-worker-1", "stale");
    set_done_worker_meta(&worker1, 2, false, 13);
    drop(worker1);
    assert!(staging::analysis_staging_db_path(tmp.path(), &ds_id.0, 1).exists());

    let action = prepare_analysis_staging_startup(&options, &[0], 1, None).expect("startup plan");

    assert_eq!(action, AnalysisStartupAction::RunWorkers);
    let worker0 = staging::open_analysis_staging(tmp.path(), &ds_id.0, 0).unwrap();
    let (_artifacts, _timeline, index) = staging::analysis_staging_counts(&worker0).unwrap();
    assert_eq!(index, 0);
    assert_eq!(
        staging::get_worker_meta(&worker0, "status")
            .unwrap()
            .as_deref(),
        Some("pending")
    );
    assert_eq!(
        staging::get_worker_meta(&worker0, "worker_count")
            .unwrap()
            .as_deref(),
        Some("1")
    );
    assert!(!staging::analysis_staging_db_path(tmp.path(), &ds_id.0, 1).exists());
}

#[test]
fn done_unmerged_matching_layout_resumes_with_merge_only() {
    let tmp = TempDir::new().unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let options = analysis_options(
        &tmp,
        db_path,
        ds_id.clone(),
        ImportAnalysisMode::MetadataOnly,
    );
    let worker_conn = staging::open_analysis_staging(tmp.path(), &ds_id.0, 0).unwrap();
    insert_staged_index_doc(&worker_conn, "ready-to-merge", "keep for merge");
    set_done_worker_meta(&worker_conn, 1, false, 5);
    drop(worker_conn);

    let action = prepare_analysis_staging_startup(&options, &[0], 1, None).expect("startup plan");

    assert_eq!(action, AnalysisStartupAction::MergeOnly);
    let worker_conn = staging::open_analysis_staging(tmp.path(), &ds_id.0, 0).unwrap();
    let (_artifacts, _timeline, index) = staging::analysis_staging_counts(&worker_conn).unwrap();
    assert_eq!(index, 1);
    assert_eq!(
        staging::get_worker_meta(&worker_conn, "merged")
            .unwrap()
            .as_deref(),
        Some("false")
    );
}

#[test]
fn analysis_worker_staging_open_creates_expected_tables() {
    let tmp = TempDir::new().unwrap();
    let conn = staging::open_analysis_staging(tmp.path(), "ds-1", 0).unwrap();
    for table in [
        "artifact_rows",
        "timeline_rows",
        "index_docs",
        "worker_meta",
    ] {
        let name: String = conn
            .query_row(
                "SELECT name FROM sqlite_master WHERE type='table' AND name=?1",
                params![table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(name, table);
    }
}

#[test]
fn post_import_runtime_skips_non_rbd_sources() {
    let tmp = TempDir::new().unwrap();
    let (db_path, data_source_id) = setup_source_db(&tmp);
    let options = post_import_options(
        &tmp,
        db_path,
        data_source_id,
        ImportAnalysisMode::BudgetedContent,
    );

    let runtime =
        source_reader::prepare_derived_runtime(&options).expect("prepare non-RBD analysis runtime");

    assert!(runtime.is_none());
}

#[test]
fn post_import_rbd_runtime_rejects_an_unregistered_revision() {
    let tmp = TempDir::new().unwrap();
    let (db_path, data_source_id) = setup_source_db(&tmp);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    conn.execute(
        "UPDATE data_sources SET kind = 'ceph_rbd' WHERE id = ?1",
        [&data_source_id.0],
    )
    .unwrap();
    let options = post_import_options(
        &tmp,
        db_path,
        data_source_id,
        ImportAnalysisMode::BudgetedContent,
    );

    let error = match source_reader::prepare_derived_runtime(&options) {
        Ok(_) => panic!("derived analysis must not fall back to the host reader"),
        Err(error) => error,
    };

    assert!(error.contains("Query returned no rows"), "{error}");
}

#[test]
fn analysis_pool_respects_worker_limit_and_writes_temp_db() {
    let tmp = TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("evidence")).unwrap();
    std::fs::write(tmp.path().join("evidence").join("a.txt"), "marker").unwrap();
    std::fs::write(tmp.path().join("evidence").join("b.txt"), "marker").unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file(&conn, "f-a", &ds_id, "a.txt");
    insert_file(&conn, "f-b", &ds_id, "b.txt");
    drop(conn);

    let cancel = Arc::new(AtomicBool::new(false));
    let mut options = analysis_options(
        &tmp,
        db_path,
        ds_id.clone(),
        ImportAnalysisMode::BudgetedContent,
    );
    options.cancel_token = cancel;
    let stats = run_import_analysis_staging(options, None).unwrap();

    assert_eq!(stats.worker_ids, vec![0]);
    assert_eq!(stats.processed_count, 2);
    let worker_conn = staging::open_analysis_staging(tmp.path(), &ds_id.0, 0).unwrap();
    let (_artifacts, timeline, index) = staging::analysis_staging_counts(&worker_conn).unwrap();
    assert_eq!(timeline, 0);
    assert!(index > 0);
    assert_eq!(
        staging::get_worker_meta(&worker_conn, "merged")
            .unwrap()
            .as_deref(),
        Some("true")
    );
}

#[test]
fn analysis_worker_writes_only_own_temp_db() {
    let tmp = TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("evidence")).unwrap();
    std::fs::write(tmp.path().join("evidence").join("a.txt"), "alpha").unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file(&conn, "f-a", &ds_id, "a.txt");
    drop(conn);

    let cancel = Arc::new(AtomicBool::new(false));
    let mut options = analysis_options(
        &tmp,
        db_path,
        ds_id.clone(),
        ImportAnalysisMode::BudgetedContent,
    );
    options.cancel_token = cancel;
    let stats = run_import_analysis_staging(options, None).unwrap();

    assert_eq!(stats.worker_ids, vec![0]);
    assert!(staging::analysis_staging_db_path(tmp.path(), &ds_id.0, 0).exists());
    assert!(!staging::analysis_staging_db_path(tmp.path(), &ds_id.0, 1).exists());
}

#[test]
fn analysis_tasks_include_title_case_file_entry_type() {
    let tmp = TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("evidence")).unwrap();
    std::fs::write(tmp.path().join("evidence").join("a.txt"), "alpha").unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file_with_type(&conn, "f-a", &ds_id, "a.txt", "File");
    drop(conn);

    assert_eq!(count_analysis_file_tasks(&db_path, &ds_id).unwrap(), 1);
    let page = fetch_analysis_file_page(
        &persistence_sqlite::open_existing_source(&db_path).unwrap(),
        &ds_id,
        None,
        None,
        10,
    )
    .unwrap();
    assert_eq!(page.len(), 1);

    let stats = run_import_analysis_staging(
        analysis_options(
            &tmp,
            db_path,
            ds_id.clone(),
            ImportAnalysisMode::BudgetedContent,
        ),
        None,
    )
    .unwrap();
    assert_eq!(stats.processed_count, 1);
    assert_eq!(stats.timeline_count, 0);
}

#[test]
fn analysis_file_feed_uses_a_strict_path_and_id_cursor() {
    let tmp = TempDir::new().unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file_with_type(&conn, "f-b", &ds_id, "same/path.txt", "file");
    insert_file_with_type(&conn, "f-a", &ds_id, "same/path.txt", "file");
    insert_file_with_type(&conn, "f-c", &ds_id, "z/path.txt", "file");

    let first = fetch_analysis_file_page(&conn, &ds_id, None, None, 2).unwrap();
    assert_eq!(
        first
            .iter()
            .map(|task| task.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["f-a", "f-b"]
    );
    let cursor = first.last().unwrap();
    let second =
        fetch_analysis_file_page(&conn, &ds_id, Some(&cursor.path), Some(&cursor.id.0), 2).unwrap();
    assert_eq!(
        second
            .iter()
            .map(|task| task.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["f-c"]
    );
}

#[test]
fn analysis_indexing_skips_large_or_unknown_extension_files() {
    let small_text = FileEntry {
        id: FileEntryId("small".to_string()),
        parent_id: None,
        data_source_id: DataSourceId("ds".to_string()),
        path: "small.txt".to_string(),
        name: "small.txt".to_string(),
        entry_type: EntryType::File,
        size: Some(512),
        ext: Some("txt".to_string()),
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: false,
        archive: false,
        unix_mode: None,
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    };
    let large_text = FileEntry {
        size: Some(infrastructure::constants::IMPORT_TEXT_INDEX_FILE_LIMIT_BYTES + 1),
        ..small_text.clone()
    };
    let unknown = FileEntry {
        path: "blob.bin".to_string(),
        name: "blob.bin".to_string(),
        ext: Some("bin".to_string()),
        ..small_text.clone()
    };

    let passwd = FileEntry {
        path: "etc/passwd".to_string(),
        name: "passwd".to_string(),
        ext: None,
        ..small_text.clone()
    };

    assert!(matches!(
        text_candidate(&small_text, DataSourcePlatform::Linux),
        TextCandidate::KnownText
    ));
    assert!(!matches!(
        text_candidate(&large_text, DataSourcePlatform::Linux),
        TextCandidate::KnownText
    ));
    assert!(!matches!(
        text_candidate(&unknown, DataSourcePlatform::Linux),
        TextCandidate::KnownText
    ));
    assert_eq!(
        text_candidate(&unknown, DataSourcePlatform::Linux),
        TextCandidate::Sniff
    );
    assert!(matches!(
        text_candidate(&passwd, DataSourcePlatform::Linux),
        TextCandidate::KnownText
    ));
    assert!(!matches!(
        text_candidate(&passwd, DataSourcePlatform::Windows),
        TextCandidate::KnownText
    ));
}

#[test]
fn analysis_text_policy_supports_server_configs_and_bounded_sniffing() {
    let mut file = FileEntry {
        id: FileEntryId("config".to_string()),
        parent_id: None,
        data_source_id: DataSourceId("ds".to_string()),
        path: "etc/service.conf".to_string(),
        name: "service.conf".to_string(),
        entry_type: EntryType::File,
        size: Some(12),
        ext: Some("conf".to_string()),
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: false,
        archive: false,
        unix_mode: None,
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    };
    for extension in [
        "sql",
        "cfg",
        "ini",
        "yaml",
        "yml",
        "toml",
        "properties",
        "rb",
        "py",
        "sh",
        "ps1",
        "bat",
        "cmd",
    ] {
        file.ext = Some(extension.to_string());
        file.name = format!("service.{extension}");
        assert!(
            matches!(
                text_candidate(&file, DataSourcePlatform::Windows),
                TextCandidate::KnownText
            ),
            "{extension}"
        );
    }
    file.ext = Some("dat".to_string());
    file.name = "config.dat".to_string();
    file.size = Some(64 * 1024);
    assert_eq!(
        classify_text_content(b"key: value\n", &file, DataSourcePlatform::Windows)
            .expect("UTF-8 sniff"),
        search::TextContentStatus::TextUtf8
    );
    assert!(classify_text_content(&[0, 1, 2, 0, 4], &file, DataSourcePlatform::Windows).is_err());
}

#[test]
fn analysis_text_indexing_raw_exfat_uses_bytes_only_reader() {
    let _hook_guard = TEST_HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new().unwrap();
    let raw_path = tmp.path().join("text-exfat.raw");
    write_exfat_text_raw_fixture(&raw_path).unwrap();

    let (db_path, ds_id) =
        setup_raw_source_db(&tmp, "case-raw-exfat-index", "ds-raw-exfat-index", raw_path);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file_with_options(
        &conn,
        "file-raw-exfat-index",
        &ds_id,
        "LARGE.TXT",
        "LARGE.TXT",
        EntryType::File,
        Some(1536),
        Some("txt"),
        false,
    );
    drop(conn);

    let mut options = analysis_options(
        &tmp,
        db_path,
        ds_id.clone(),
        ImportAnalysisMode::BudgetedContent,
    );
    options.enable_content_extraction = false;
    options.enable_text_indexing = true;

    let stats = run_import_analysis_staging(options, None).unwrap();

    assert_eq!(stats.processed_count, 1);
    assert_eq!(stats.artifact_count, 0);
    assert_eq!(stats.indexed_count, 1);
    assert_eq!(stats.warning_count, 0);

    let worker_conn = staging::open_analysis_staging(tmp.path(), &ds_id.0, 0).unwrap();
    let (text, truncated): (String, i32) = worker_conn
        .query_row(
            "SELECT text, truncated FROM index_docs WHERE file_id = 'file-raw-exfat-index'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(text.starts_with("AAAA"));
    assert_eq!(truncated, 0);
}

#[test]
fn analysis_worker_uses_bounded_content_reads_for_each_consumer() {
    let _hook_guard = TEST_HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new().unwrap();
    let evidence_dir = tmp.path().join("evidence");
    let prefetch_dir = evidence_dir.join("Windows").join("Prefetch");
    std::fs::create_dir_all(&prefetch_dir).unwrap();
    let file_name = "APP.EXE-12345678.pf";
    std::fs::write(prefetch_dir.join(file_name), b"fake prefetch text").unwrap();

    let (db_path, ds_id) = setup_source_db(&tmp);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file_with_options(
        &conn,
        "file-cache-pf",
        &ds_id,
        "Windows/Prefetch/APP.EXE-12345678.pf",
        "APP.EXE-12345678.pf",
        EntryType::File,
        Some(17),
        Some("txt"),
        false,
    );
    drop(conn);

    let mut options = analysis_options(
        &tmp,
        db_path,
        ds_id.clone(),
        ImportAnalysisMode::BudgetedContent,
    );
    options.enable_content_extraction = true;
    options.enable_text_indexing = true;

    let stats = run_import_analysis_staging(options, None).unwrap();

    assert_eq!(stats.processed_count, 1);
}

#[test]
fn analysis_artifact_extraction_defers_windows_parser_to_source_analysis() {
    let _hook_guard = TEST_HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new().unwrap();
    let raw_path = tmp.path().join("artifact-exfat.raw");
    let image_file_name = "$IABCDEF";
    write_exfat_single_file_raw_fixture(
        &raw_path,
        image_file_name,
        &recycle_bin_i_file_bytes("C:\\Users\\alice\\Desktop\\deleted.txt"),
    )
    .unwrap();

    let (db_path, ds_id) = setup_raw_source_db(
        &tmp,
        "case-raw-exfat-artifact",
        "ds-raw-exfat-artifact",
        raw_path,
    );
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file_with_options(
        &conn,
        image_file_name,
        &ds_id,
        "$Recycle.Bin/$IABCDEF",
        image_file_name,
        EntryType::File,
        Some(infrastructure::constants::IMPORT_TEXT_INDEX_FILE_LIMIT_BYTES + 4096),
        None,
        false,
    );
    drop(conn);

    let mut options = analysis_options(
        &tmp,
        db_path.clone(),
        ds_id.clone(),
        ImportAnalysisMode::FullContent,
    );
    options.enable_content_extraction = true;
    options.enable_text_indexing = false;

    let stats = run_import_analysis_staging(options, None).unwrap();

    assert_eq!(stats.processed_count, 1);
    assert_eq!(stats.artifact_count, 0);
    assert_eq!(stats.indexed_count, 1);
    assert_eq!(stats.warning_count, 0);

    let main_conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    let artifacts = persistence_source::repositories::artifact_repo::ArtifactRepo::new(&main_conn)
        .list_by_family(None)
        .unwrap();
    assert!(artifacts.is_empty());
}

#[test]
fn disabled_import_content_reads_keep_analysis_bounded() {
    let tmp = TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("evidence")).unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file(&conn, "missing-text", &ds_id, "missing.txt");
    insert_file(
        &conn,
        "missing-pf",
        &ds_id,
        "Windows/Prefetch/MISSING.EXE-12345678.pf",
    );
    drop(conn);

    let stats = run_import_analysis_staging(
        analysis_options(
            &tmp,
            db_path,
            ds_id.clone(),
            ImportAnalysisMode::MetadataOnly,
        ),
        None,
    )
    .unwrap();

    assert_eq!(stats.processed_count, 2);
    assert_eq!(stats.timeline_count, 0);
    assert_eq!(stats.artifact_count, 0);
    assert_eq!(stats.indexed_count, 2);
    assert_eq!(stats.warning_count, 0);
    assert_eq!(stats.skipped_count, 0);
}

#[test]
fn analysis_warning_partial_semantics_are_preserved_after_startup_guard() {
    let tmp = TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("evidence")).unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file(&conn, "missing-text", &ds_id, "missing.txt");
    drop(conn);

    let stats = run_import_analysis_staging(
        analysis_options(
            &tmp,
            db_path,
            ds_id.clone(),
            ImportAnalysisMode::BudgetedContent,
        ),
        None,
    )
    .unwrap();

    assert_eq!(stats.processed_count, 1);
    assert_eq!(stats.warning_count, 1);
    assert_eq!(stats.skipped_count, 1);
    assert_eq!(stats.failed_count, 0);
    let worker_conn = staging::open_analysis_staging(tmp.path(), &ds_id.0, 0).unwrap();
    assert_eq!(
        staging::get_worker_meta(&worker_conn, "status")
            .unwrap()
            .as_deref(),
        Some("done")
    );
}

#[test]
fn cancelled_analysis_keeps_cancel_error_and_unmerged_worker_status() {
    let tmp = TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("evidence")).unwrap();
    let (db_path, ds_id) = setup_source_db(&tmp);
    let conn = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file(&conn, "f-a", &ds_id, "a.txt");
    drop(conn);

    let cancel = Arc::new(AtomicBool::new(true));
    let mut options = analysis_options(
        &tmp,
        db_path,
        ds_id.clone(),
        ImportAnalysisMode::MetadataOnly,
    );
    options.cancel_token = cancel;

    let result = run_import_analysis_staging(options, None);

    assert!(matches!(result, Err(ref error) if error.to_string().contains("cancelled")));
    let worker_conn = staging::open_analysis_staging(tmp.path(), &ds_id.0, 0).unwrap();
    assert_eq!(
        staging::get_worker_meta(&worker_conn, "status")
            .unwrap()
            .as_deref(),
        Some("cancelled")
    );
    assert_eq!(
        staging::get_worker_meta(&worker_conn, "merged")
            .unwrap()
            .as_deref(),
        Some("false")
    );
}

#[test]
fn worker_startup_failure_preserves_the_source_registration_error() {
    let tmp = TempDir::new().unwrap();
    let (db_path, source_id) = setup_source_db(&tmp);
    let source = persistence_sqlite::open_existing_source(&db_path).unwrap();
    insert_file(&source, "text", &source_id, "evidence.txt");
    let options = analysis_options(
        &tmp,
        db_path,
        source_id.clone(),
        ImportAnalysisMode::BudgetedContent,
    );
    let case = persistence_sqlite::open_existing(&tmp.path().join("app.db")).unwrap();
    case.execute(
        "UPDATE data_sources SET schema_version=NULL WHERE id=?1",
        [&source_id.0],
    )
    .unwrap();
    let error = run_import_analysis_staging(options, None).unwrap_err();
    assert!(matches!(error, ImportAnalysisError::Evidence(_)), "{error}");
    assert!(
        error
            .to_string()
            .contains("missing source DB schema version"),
        "{error}"
    );
    let worker = staging::open_analysis_staging(tmp.path(), &source_id.0, 0).unwrap();
    assert_ne!(
        staging::get_worker_meta(&worker, "merged")
            .unwrap()
            .as_deref(),
        Some("true")
    );
}

#[test]
fn producer_never_buffers_more_than_queue_bound() {
    assert_eq!(analysis_task_queue_bound(1), 256);
    assert_eq!(analysis_task_queue_bound(4), 1024);
}
