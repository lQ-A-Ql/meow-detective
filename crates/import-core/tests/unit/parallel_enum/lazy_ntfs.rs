use super::*;
use crate::import_pipeline::{partition::build_partition_work_typed_with_factory, ImportProfiler};
use crate::parallel_enum::partition_work::enumerate_single_partition;
use domain::import::benchmark::{ImportBenchmarkPhase as Phase, ImportBenchmarkState as State};
use domain::DataSourceKind;
use evidence_access::datasource_service::{
    ImageFilesystemCandidate, ImageFilesystemKind, ImageFilesystemSource,
};

use persistence_source::staging::{EnumerationCounts, StagingSession};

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
    build_partition_work_typed_with_factory(path, &kind, 1, "NTFS", "ntfs", &[candidate()], None)
        .unwrap()
}

#[test]
fn lazy_planning_does_not_open_the_evidence_and_preserves_the_candidate() {
    let mut plan = candidate();
    plan.source = ImageFilesystemSource::GptPartition;
    plan.offset = 4096;
    plan.length = Some(1234567);
    let work = build_partition_work_typed_with_factory(
        std::path::Path::new("missing-synthetic.E01"),
        &DataSourceKind::E01,
        1,
        "NTFS",
        "ntfs",
        std::slice::from_ref(&plan),
        None,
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
fn direct_ntfs_rejects_reuse_of_stale_sqlite_counts() {
    let temp = tempfile::TempDir::new().unwrap();
    let mut conn = StagingSession::open_partition(temp.path(), "done-source", 1).unwrap();
    StagingRepo::complete_enum(
        &mut conn,
        EnumerationCounts {
            file_count: 7,
            dir_count: 3,
            total_size: 8193,
        },
    )
    .unwrap();
    drop(conn);
    let profiler = ImportProfiler::default();
    let result = enumerate_single_partition(
        temp.path(),
        "done-source",
        deferred(&temp.path().join("missing.raw"), DataSourceKind::Raw),
        &AtomicBool::new(false),
        None,
        None,
        Some(profiler.clone()),
    );
    assert!(result.error.is_some());
    assert_eq!(result.file_count, 0);
    assert!(profiler
        .report()
        .samples
        .iter()
        .any(|s| s.phase == Phase::MftReaderOpen));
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
    let work = build_partition_work_typed_with_factory(
        &path,
        &DataSourceKind::Raw,
        1,
        "NTFS",
        "ntfs",
        &[plan],
        None,
    )
    .unwrap();
    let profiler = ImportProfiler::default();
    let result = enumerate_single_partition(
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
    let conn = StagingSession::open_partition(temp.path(), "invalid-source", 1).unwrap();
    fixtures::insert_file(
        &conn,
        &fixtures::StagingFile::new(
            "old-mft-row",
            "invalid-source",
            "",
            "old",
            domain::EntryType::File,
        ),
    )
    .unwrap();
    drop(conn);
    let profiler = ImportProfiler::default();
    let result = enumerate_single_partition(
        temp.path(),
        "invalid-source",
        deferred(&path, DataSourceKind::E01),
        &AtomicBool::new(false),
        None,
        None,
        Some(profiler.clone()),
    );
    let conn = StagingSession::open_partition(temp.path(), "invalid-source", 1).unwrap();
    assert!(
        result.error.as_ref().is_some_and(|error| error
            .to_string()
            .contains("NTFS initialized size exceeds stream size")),
        "{:?}",
        result.error
    );
    assert!(fixtures::file(&conn, "old-mft-row").unwrap().is_some());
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
    let result = enumerate_single_partition(
        temp.path(),
        "cancel-source",
        work,
        &AtomicBool::new(true),
        None,
        None,
        Some(profiler.clone()),
    );
    assert!(matches!(result.error, Some(ParallelEnumError::Cancelled)));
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
fn direct_ntfs_reopens_the_same_root_without_creating_a_partition_database() {
    let temp = tempfile::TempDir::new().unwrap();
    let path = temp.path().join("stage-error.raw");
    std::fs::write(&path, fixture::image(96)).unwrap();
    let source = crate::tests::staging_support::NativeSourceFixture::new(temp.path(), "db-source");
    let root =
        crate::tests::staging_support::seed_placeholder(&source.conn, "db-source", 1, "NTFS");
    let work = deferred(&path, DataSourceKind::Raw);
    let result = enumerate_single_partition(
        temp.path(),
        "db-source",
        work,
        &AtomicBool::new(false),
        None,
        None,
        None,
    );
    assert!(result.error.is_none(), "{:?}", result.error);
    let mut catalog = staging::catalog_merge(&source.conn, "db-source")
        .unwrap()
        .initial_build();
    let cancel = AtomicBool::new(false);
    let merged = result
        .direct
        .unwrap()
        .append(&mut catalog, "db-source", "NTFS", &cancel, None)
        .unwrap();
    catalog.finish(&cancel).unwrap();
    assert_eq!(merged, 81);
    let rows = source.catalog_records();
    assert_eq!(rows.len(), 82);
    assert!(rows.iter().any(|r| r.id == root && r.path.is_empty()));
    assert!(rows
        .iter()
        .any(|r| r.id == "mft:1:95" && r.parent_id.as_ref() == Some(&root)));
    assert!(!staging::staging_db_path(temp.path(), "db-source", 1).exists());
}

#[test]
fn completion_marker_failure_is_a_partition_failure() {
    let temp = tempfile::TempDir::new().unwrap();
    let conn = StagingSession::open_partition(temp.path(), "completion-source", 0).unwrap();
    fixtures::reject_completion(&conn).unwrap();
    drop(conn);
    let work = fake_partitions(1, 3, Duration::ZERO).pop().unwrap();
    let profiler = ImportProfiler::default();
    let result = enumerate_single_partition(
        temp.path(),
        "completion-source",
        work,
        &AtomicBool::new(false),
        None,
        None,
        Some(profiler.clone()),
    );
    let conn = StagingSession::open_partition(temp.path(), "completion-source", 0).unwrap();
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
    let result = enumerate_single_partition(
        temp.path(),
        "invalid-source",
        work,
        &AtomicBool::new(false),
        None,
        None,
        Some(profiler.clone()),
    );
    assert!(matches!(result.error, Some(ParallelEnumError::InvalidPlan)));
    assert!(!profiler
        .report()
        .samples
        .iter()
        .any(|sample| sample.phase == Phase::MftReaderOpen));
}

#[test]
fn cancellation_after_a_parallel_batch_discards_the_direct_partition() {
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
        None,
    );
    assert!(matches!(result.error, Some(ParallelEnumError::Cancelled)));
    assert!(result.direct.is_none());
    assert!(!staging::staging_db_path(temp.path(), "cancel-parallel", 1).exists());
}
