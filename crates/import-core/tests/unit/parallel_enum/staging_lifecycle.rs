use super::*;
use persistence_source::staging::{NtfsStagingRepo as Repo, StagingReadAccess, StagingSession};

fn run(
    stage: &mut StagingSession,
    path: &std::path::Path,
    source: &str,
    partition: usize,
    cancel: &AtomicBool,
    progress: Option<&dyn Fn(u64, u64)>,
) -> Result<EnumerationStats, ParallelEnumError> {
    crate::parallel_enum::ntfs::enumerate_ntfs_reader_to_staging(
        stage,
        Box::new(evidence_core::RawImageReader::open(path).unwrap()),
        source,
        partition,
        0,
        cancel,
        None,
        progress,
    )
}
fn assert_source(stage: &impl StagingReadAccess, source: &str, partition: usize, rows: u64) {
    assert_eq!(
        Repo::meta(stage, "source_id").unwrap().as_deref(),
        Some(source)
    );
    assert_eq!(
        Repo::meta(stage, "partition").unwrap().as_deref(),
        Some(partition.to_string().as_str())
    );
    assert_eq!(fixtures::file_count(stage).unwrap(), rows);
}
#[test]
fn cancelled_rerun_rolls_back_old_catalog_and_retry_replaces_identity_and_counts() {
    let temp = tempfile::tempdir().unwrap();
    let mut stage = StagingSession::open_partition(temp.path(), "lifecycle", 1).unwrap();
    let small = temp.path().join("small.raw");
    std::fs::write(&small, ntfs_fixture::image(96)).unwrap();
    let big = temp.path().join("big.raw");
    std::fs::write(&big, ntfs_fixture::image(20_001)).unwrap();
    let cancel = AtomicBool::new(false);
    let first = run(&mut stage, &small, "old", 1, &cancel, None).unwrap();
    assert_eq!(first.file_count + first.dir_count, 82);
    let failed = run(
        &mut stage,
        &big,
        "cancelled",
        7,
        &cancel,
        Some(&|_, _| cancel.store(true, Ordering::Release)),
    );
    assert!(matches!(failed, Err(ParallelEnumError::Cancelled)));
    assert!(stage.is_autocommit());
    assert_source(&stage, "old", 1, 82);
    cancel.store(false, Ordering::Release);
    let retried = run(&mut stage, &small, "new", 9, &cancel, None).unwrap();
    assert_eq!(retried.file_count + retried.dir_count, 82);
    assert_source(&stage, "new", 9, 82);
}
#[test]
fn deferred_commit_failure_keeps_previous_rows_and_unpublished_counts() {
    let temp = tempfile::tempdir().unwrap();
    let mut stage = StagingSession::open_partition(temp.path(), "commit", 1).unwrap();
    let path = temp.path().join("disk.raw");
    std::fs::write(&path, ntfs_fixture::image(96)).unwrap();
    let cancel = AtomicBool::new(false);
    run(&mut stage, &path, "old", 1, &cancel, None).unwrap();
    fixtures::ntfs::fail_commit_after_record(&stage, 16).unwrap();
    assert!(run(&mut stage, &path, "failed", 2, &cancel, None).is_err());
    assert!(stage.is_autocommit());
    assert_source(&stage, "old", 1, 82);
    fixtures::ntfs::clear_commit_failure(&stage).unwrap();
    let retry = run(&mut stage, &path, "retry", 3, &cancel, None).unwrap();
    assert_eq!(retry.file_count + retry.dir_count, 82);
    assert_source(&stage, "retry", 3, 82);
}
#[test]
fn controlled_disk_full_rolls_back_then_allows_retry() {
    let temp = tempfile::tempdir().unwrap();
    let mut stage = StagingSession::open_partition(temp.path(), "full", 1).unwrap();
    let small = temp.path().join("small.raw");
    std::fs::write(&small, ntfs_fixture::image(96)).unwrap();
    let cancel = AtomicBool::new(false);
    run(&mut stage, &small, "old", 1, &cancel, None).unwrap();
    fixtures::ntfs::limit_additional_pages(&stage, 2).unwrap();
    let big = temp.path().join("big.raw");
    std::fs::write(&big, ntfs_fixture::image(20_001)).unwrap();
    let failure = run(&mut stage, &big, "full", 2, &cancel, None).unwrap_err();
    assert!(
        matches!(failure, ParallelEnumError::Staging(ref error) if fixtures::ntfs::is_disk_full(error))
    );
    assert!(stage.is_autocommit());
    assert_source(&stage, "old", 1, 82);
    fixtures::ntfs::restore_page_limit(&stage).unwrap();
    run(&mut stage, &small, "retry", 3, &cancel, None).unwrap();
    assert_source(&stage, "retry", 3, 82);
}

#[test]
fn deadline_after_a_real_mft_batch_restores_the_previous_catalog_without_cancellation() {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/ntfs-deadline");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::Builder::new().tempdir_in(workspace).unwrap();
    let mut stage = StagingSession::open_partition(directory.path(), "deadline", 1).unwrap();
    let path = directory.path().join("catalog.raw");
    std::fs::write(&path, ntfs_fixture::image(96)).unwrap();
    let cancel = AtomicBool::new(false);
    run(&mut stage, &path, "old", 1, &cancel, None).unwrap();
    let deadline = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        + Duration::from_secs(2);
    let deadline_unix_ms = u64::try_from(deadline.as_millis()).unwrap();
    let progressed = AtomicBool::new(false);
    let result = crate::parallel_enum::ntfs::enumerate_ntfs_reader_to_staging(
        &mut stage,
        Box::new(evidence_core::RawImageReader::open(&path).unwrap()),
        "expired",
        2,
        0,
        &cancel,
        Some(deadline_unix_ms),
        Some(&|_, _| {
            progressed.store(true, Ordering::Release);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap();
            std::thread::sleep(deadline.saturating_sub(now) + Duration::from_millis(2));
        }),
    );
    assert!(matches!(
        result,
        Err(ParallelEnumError::Io(error)) if error.kind() == io::ErrorKind::TimedOut
    ));
    assert!(progressed.load(Ordering::Acquire));
    assert!(!cancel.load(Ordering::Acquire));
    assert!(stage.is_autocommit());
    assert_source(&stage, "old", 1, 82);
    run(&mut stage, &path, "retry", 3, &cancel, None).unwrap();
    assert_source(&stage, "retry", 3, 82);
}
