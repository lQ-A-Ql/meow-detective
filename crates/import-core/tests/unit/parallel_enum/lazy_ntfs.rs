use super::*;
use crate::import_pipeline::{build_partition_work, ImportProfiler};
use crate::parallel_enum::partition_work::enumerate_single_partition_profiled;
use domain::DataSourceKind;
use evidence_access::datasource_service::{
    ImageFilesystemCandidate, ImageFilesystemKind, ImageFilesystemSource,
};
use transport::dto::import_benchmark::{
    ImportBenchmarkPhaseDto as Phase, ImportBenchmarkStateDto as State,
};

use super::ntfs_fixture as fixture;

fn candidate() -> ImageFilesystemCandidate {
    ImageFilesystemCandidate {
        partition_index: Some(1),
        partition_name: Some("volume".into()),
        kind: ImageFilesystemKind::Ntfs,
        offset: 0,
        length: None,
        source: ImageFilesystemSource::DirectVolume,
        lvm_identity: None,
    }
}

fn deferred(path: &std::path::Path, kind: DataSourceKind) -> PartitionWork {
    build_partition_work(path, &kind, 1, "NTFS", "ntfs", &[candidate()]).unwrap()
}

#[test]
fn lazy_planning_does_not_open_the_evidence_and_preserves_the_candidate() {
    let mut plan = candidate();
    plan.source = ImageFilesystemSource::GptPartition;
    plan.offset = 4096;
    plan.length = Some(1234567);
    let work = build_partition_work(
        std::path::Path::new("missing-synthetic.E01"),
        &DataSourceKind::E01,
        1,
        "NTFS",
        "ntfs",
        &[plan.clone()],
    )
    .unwrap();
    match work.strategy {
        PartitionEnumStrategy::NtfsDeferred(deferred) => assert_eq!(deferred.candidate, plan),
        PartitionEnumStrategy::Generic(_) | PartitionEnumStrategy::Factory(_) => {
            panic!("expected a deferred reader")
        }
    }
}

#[test]
fn lazy_eligibility_excludes_other_sources_and_non_direct_views() {
    let plan = candidate();
    for kind in [
        DataSourceKind::LocalDisk,
        DataSourceKind::AndroidSparse,
        DataSourceKind::LogicalDirectory,
        DataSourceKind::LogicalArchive,
        DataSourceKind::CephRbd,
        DataSourceKind::CephFs,
    ] {
        assert!(!NtfsPartitionPlan::eligible(&kind, &plan));
    }
    let mut lvm = plan.clone();
    lvm.source = ImageFilesystemSource::LvmLogicalVolume;
    assert!(!NtfsPartitionPlan::eligible(&DataSourceKind::Raw, &lvm));
    let mut other_fs = plan;
    other_fs.kind = ImageFilesystemKind::Fat;
    assert!(!NtfsPartitionPlan::eligible(
        &DataSourceKind::Raw,
        &other_fs
    ));
}

#[test]
fn completed_staging_reuses_results_without_opening_a_missing_source() {
    let temp = tempfile::TempDir::new().unwrap();
    let conn = staging::open_partition_staging(temp.path(), "done-source", 1).unwrap();
    staging::set_staging_meta(&conn, "status", "done").unwrap();
    drop(conn);
    let profiler = ImportProfiler::default();
    let result = enumerate_single_partition_profiled(
        temp.path(),
        "done-source",
        deferred(&temp.path().join("missing.raw"), DataSourceKind::Raw),
        &AtomicBool::new(false),
        None,
        None,
        Some(profiler.clone()),
    );
    assert!(result.error.is_none());
    assert!(profiler.report().samples.is_empty());
}

#[test]
fn prefixed_volume_keeps_its_read_offset_and_only_builds_the_backfill_reader() {
    let temp = tempfile::TempDir::new().unwrap();
    let path = temp.path().join("prefixed.raw");
    let volume = fixture::image(96);
    let mut image = vec![0; 512];
    image.extend_from_slice(&volume);
    std::fs::write(&path, image).unwrap();
    let mut plan = candidate();
    plan.offset = 512;
    plan.length = Some(volume.len() as u64);
    plan.source = ImageFilesystemSource::MbrPartition;
    let work =
        build_partition_work(&path, &DataSourceKind::Raw, 1, "NTFS", "ntfs", &[plan]).unwrap();
    let profiler = ImportProfiler::default();
    let result = enumerate_single_partition_profiled(
        temp.path(),
        "prefix-source",
        work,
        &AtomicBool::new(false),
        None,
        None,
        Some(profiler.clone()),
    );
    assert!(result.error.is_none(), "{:?}", result.error);
    let report = profiler.report();
    let backfill = report
        .samples
        .iter()
        .find(|sample| sample.phase == Phase::MftDirReaderBuild)
        .unwrap();
    assert_eq!(backfill.filesystem_builds, 1);
}

#[test]
fn invalid_mft_stream_preserves_unmodified_staging_and_reports_failure() {
    let temp = tempfile::TempDir::new().unwrap();
    let path = temp.path().join("invalid-stream.E01");
    let mut bytes = fixture::image(96);
    let mut attr = fixture::MFT_OFFSET + 56;
    while u32::from_le_bytes(bytes[attr..attr + 4].try_into().unwrap()) != 0x80 {
        attr += u32::from_le_bytes(bytes[attr + 4..attr + 8].try_into().unwrap()) as usize;
    }
    bytes[attr + 48..attr + 56].copy_from_slice(&0u64.to_le_bytes());
    fixture::write_e01(&path, &bytes).unwrap();
    let conn = staging::open_partition_staging(temp.path(), "invalid-source", 1).unwrap();
    insert_staging_entry(&conn, "old-mft-row", "invalid-source");
    staging::set_staging_meta(&conn, "enum_strategy", "mft").unwrap();
    drop(conn);
    let profiler = ImportProfiler::default();
    let result = enumerate_single_partition_profiled(
        temp.path(),
        "invalid-source",
        deferred(&path, DataSourceKind::E01),
        &AtomicBool::new(false),
        None,
        None,
        Some(profiler.clone()),
    );
    let conn = staging::open_partition_staging(temp.path(), "invalid-source", 1).unwrap();
    assert!(
        result.error.as_ref().is_some_and(|error| error
            .to_string()
            .contains("NTFS initialized size exceeds stream size")),
        "{:?}",
        result.error
    );
    assert!(result.warnings.is_empty());
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM file_entries WHERE id = 'old-mft-row'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    assert_eq!(
        staging::get_staging_meta(&conn, "enum_strategy").unwrap(),
        Some("mft".into())
    );
    let report = profiler.report();
    let parameters = report
        .samples
        .iter()
        .find(|sample| sample.phase == Phase::MftParams)
        .unwrap();
    assert_eq!(parameters.state, State::Failed);
    assert_eq!(parameters.filesystem_builds, 0);
}

#[test]
fn cancelled_scan_reports_cancelled_enumeration() {
    let temp = tempfile::TempDir::new().unwrap();
    let work = deferred(&temp.path().join("missing.raw"), DataSourceKind::Raw);
    let profiler = ImportProfiler::default();
    let result = enumerate_single_partition_profiled(
        temp.path(),
        "cancel-source",
        work,
        &AtomicBool::new(true),
        None,
        None,
        Some(profiler.clone()),
    );
    assert!(matches!(result.error, Some(ParallelEnumError::Cancelled)));
    assert!(result.warnings.is_empty());
    let report = profiler.report();
    let enumeration = report
        .samples
        .iter()
        .find(|sample| sample.phase == Phase::Enumeration)
        .unwrap();
    assert_eq!(enumeration.state, State::Cancelled);
    assert_eq!(enumeration.failures, 0);
}

#[test]
fn sqlite_stage_failure_restores_empty_staging() {
    let temp = tempfile::TempDir::new().unwrap();
    let path = temp.path().join("stage-error.raw");
    std::fs::write(&path, fixture::image(96)).unwrap();
    let conn = staging::open_partition_staging(temp.path(), "db-source", 1).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_insert BEFORE INSERT ON ntfs_entries BEGIN SELECT RAISE(ABORT, 'synthetic stage failure'); END").unwrap();
    drop(conn);
    let work = deferred(&path, DataSourceKind::Raw);
    let result = enumerate_single_partition(
        temp.path(),
        "db-source",
        work,
        &AtomicBool::new(false),
        None,
        None,
    );
    let conn = staging::open_partition_staging(temp.path(), "db-source", 1).unwrap();
    assert!(matches!(result.error, Some(ParallelEnumError::Db(_))));
    assert!(result.warnings.is_empty());
    assert_eq!(staging::staging_db_row_count(&conn).unwrap(), 0);
}

#[test]
fn completion_marker_failure_is_a_partition_failure() {
    let temp = tempfile::TempDir::new().unwrap();
    let conn = staging::open_partition_staging(temp.path(), "completion-source", 0).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_done BEFORE INSERT ON staging_meta WHEN NEW.key = 'status' AND NEW.value = 'done' BEGIN SELECT RAISE(ABORT, 'synthetic completion failure'); END").unwrap();
    drop(conn);
    let work = fake_partitions(1, 3, Duration::ZERO).pop().unwrap();
    let profiler = ImportProfiler::default();
    let result = enumerate_single_partition_profiled(
        temp.path(),
        "completion-source",
        work,
        &AtomicBool::new(false),
        None,
        None,
        Some(profiler.clone()),
    );
    let conn = staging::open_partition_staging(temp.path(), "completion-source", 0).unwrap();
    assert!(result
        .error
        .unwrap()
        .to_string()
        .contains("synthetic completion failure"));
    assert_eq!(
        staging::get_staging_meta(&conn, "status")
            .unwrap()
            .as_deref(),
        Some("failed")
    );
    assert_eq!(profiler.report().samples[0].state, State::Failed);
}

#[test]
fn invalid_deferred_offset_is_rejected_before_reader_initialization() {
    let temp = tempfile::TempDir::new().unwrap();
    let mut work = deferred(&temp.path().join("missing.raw"), DataSourceKind::Raw);
    work.volume_offset = 512;
    let profiler = ImportProfiler::default();
    let result = enumerate_single_partition_profiled(
        temp.path(),
        "invalid-source",
        work,
        &AtomicBool::new(false),
        None,
        None,
        Some(profiler.clone()),
    );
    assert!(matches!(result.error, Some(ParallelEnumError::InvalidPlan)));
    assert!(result.warnings.is_empty());
    assert!(!profiler
        .report()
        .samples
        .iter()
        .any(|sample| sample.phase == Phase::MftReaderOpen));
}

#[test]
fn cancellation_after_a_parallel_batch_restores_empty_staging() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("parallel-cancel.raw");
    std::fs::write(&path, fixture::image(20_003)).unwrap();
    let mut work = deferred(&path, DataSourceKind::Raw);
    work.reader_factory =
        Some(evidence_access::source_runtime::open_factory(&path, &DataSourceKind::Raw).unwrap());
    work.mft_workers = 3;
    let cancel = AtomicBool::new(false);
    let progress = |_, _| {
        cancel.store(true, Ordering::SeqCst);
    };
    let result = enumerate_single_partition(
        temp.path(),
        "cancel-parallel",
        work,
        &cancel,
        None,
        Some(&progress),
    );
    assert!(matches!(result.error, Some(ParallelEnumError::Cancelled)));
    assert!(result.warnings.is_empty());
    let conn = staging::open_partition_staging(temp.path(), "cancel-parallel", 1).unwrap();
    assert_eq!(staging::staging_db_row_count(&conn).unwrap(), 0);
    assert_ne!(
        staging::get_staging_meta(&conn, "status")
            .unwrap()
            .as_deref(),
        Some("done")
    );
}
