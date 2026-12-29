use super::*;

mod api;
use api::enumerate_partitions_parallel;
mod lazy_ntfs;
use super::{
    ntfs::mft_scan::{
        open_partition_evidence_reader, read_ntfs_mft_parameters_at, read_ntfs_mft_stream,
    },
    partition_work::enumerate_single_partition,
};
use crate::staging;
pub(super) use crate::tests::ntfs_fixture;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::DataSourceId;
use evidence_core::filesystem::root_node;
use evidence_core::{EvidenceReader, FileSystemReader, FsNode, PartitionWindowReader};
use fs_ntfs::mft_scanner::MftScanner;
use fs_ntfs::NtfsReader;
use image_e01::E01Reader;
use persistence_source::staging::StagingRepo;
use persistence_source::test_fixtures as fixtures;
use std::collections::HashSet;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use volume_bitlocker::{unlock_volume_with_recovery_password, Passphrase};

struct FakeFsReader {
    name: String,
    entry_count: usize,
    root_list_delay: Duration,
    active_lists: Arc<AtomicUsize>,
    max_active_lists: Arc<AtomicUsize>,
}

struct ActiveListGuard<'a> {
    active_lists: &'a AtomicUsize,
}

impl Drop for ActiveListGuard<'_> {
    fn drop(&mut self) {
        self.active_lists.fetch_sub(1, Ordering::SeqCst);
    }
}

impl FakeFsReader {
    fn new(
        name: impl Into<String>,
        entry_count: usize,
        root_list_delay: Duration,
        active_lists: Arc<AtomicUsize>,
        max_active_lists: Arc<AtomicUsize>,
    ) -> Self {
        Self {
            name: name.into(),
            entry_count,
            root_list_delay,
            active_lists,
            max_active_lists,
        }
    }

    fn root_files(&self) -> Vec<FsNode> {
        (0..self.entry_count)
            .map(|index| FsNode {
                name: format!("file-{index}.txt"),
                path: format!("/file-{index}.txt"),
                is_dir: false,
                size: 1,
                hidden: false,
                system: false,
                read_only: false,
                encrypted: false,
                archive: false,
                unix_mode: None,
                created_at: None,
                modified_at: None,
                accessed_at: None,
                changed_at: None,
            })
            .collect()
    }
}

impl FileSystemReader for FakeFsReader {
    fn read_capabilities(&self) -> evidence_core::FileSystemReadCapabilities {
        evidence_core::FileSystemReadCapabilities {
            range: evidence_core::FileRangeMode::Unavailable,
            seek: evidence_core::FileSeekMode::Unavailable,
        }
    }

    fn root(&self) -> io::Result<FsNode> {
        Ok(root_node())
    }

    fn list_children(&self, path: &str) -> io::Result<Vec<FsNode>> {
        if !path.is_empty() {
            return Ok(Vec::new());
        }

        let active = self.active_lists.fetch_add(1, Ordering::SeqCst) + 1;
        update_max_active(&self.max_active_lists, active);
        let _guard = ActiveListGuard {
            active_lists: &self.active_lists,
        };

        if !self.root_list_delay.is_zero() {
            std::thread::sleep(self.root_list_delay);
        }

        Ok(self.root_files())
    }

    fn open_file(&self, _path: &str) -> io::Result<Box<dyn Read>> {
        Ok(Box::new(Cursor::new(Vec::<u8>::new())))
    }

    fn data_source_name(&self) -> &str {
        &self.name
    }
}

struct FakeEvidenceReader {
    cursor: Cursor<Vec<u8>>,
    info: evidence_core::ReaderInfo,
}

impl FakeEvidenceReader {
    fn new(data: Vec<u8>) -> Self {
        Self {
            cursor: Cursor::new(data),
            info: evidence_core::ReaderInfo {
                path: std::path::PathBuf::from("fake-parallel-enum"),
                size: 0,
                kind: "fake-parallel-enum".to_string(),
            },
        }
    }
}

impl Read for FakeEvidenceReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.cursor.read(buf)
    }
}

impl Seek for FakeEvidenceReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.cursor.seek(pos)
    }
}

impl EvidenceReader for FakeEvidenceReader {
    fn info(&self) -> &evidence_core::ReaderInfo {
        &self.info
    }
}

fn update_max_active(max_active_lists: &AtomicUsize, active: usize) {
    let mut current = max_active_lists.load(Ordering::SeqCst);
    while active > current {
        match max_active_lists.compare_exchange(current, active, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) => break,
            Err(next) => current = next,
        }
    }
}

pub(super) fn fake_partition_work(
    index: usize,
    entry_count: usize,
    root_list_delay: Duration,
    active_lists: Arc<AtomicUsize>,
    max_active_lists: Arc<AtomicUsize>,
) -> PartitionWork {
    PartitionWork {
        index,
        name: format!("Partition {index}"),
        fs_kind: "FakeFs".to_string(),
        strategy: PartitionEnumStrategy::Generic(Box::new(FakeFsReader::new(
            format!("fake-{index}"),
            entry_count,
            root_list_delay,
            active_lists,
            max_active_lists,
        ))),
        source_path: PathBuf::from(format!("fake-{index}.img")),
        source_kind: domain::DataSourceKind::Raw,
        volume_offset: 0,
        reader_factory: None,
        mft_workers: 1,
    }
}

fn fake_partitions(
    count: usize,
    entry_count: usize,
    root_list_delay: Duration,
) -> Vec<PartitionWork> {
    let active_lists = Arc::new(AtomicUsize::new(0));
    let max_active_lists = Arc::new(AtomicUsize::new(0));
    (0..count)
        .map(|index| {
            fake_partition_work(
                index,
                entry_count,
                root_list_delay,
                active_lists.clone(),
                max_active_lists.clone(),
            )
        })
        .collect()
}

#[test]
fn test_default_worker_count() {
    let count = resolve_worker_count(None);
    assert!(count >= 1);
}

#[test]
fn test_resolve_worker_count() {
    assert_eq!(
        resolve_worker_count(None),
        source_kernel::resources::default_cpu_budget()
    );
    assert_eq!(resolve_worker_count(Some(0)), resolve_worker_count(None));
    assert_eq!(
        resolve_worker_count(Some(2)),
        2.min(resolve_worker_count(None))
    );
    assert_eq!(
        resolve_worker_count(Some(999)),
        source_kernel::resources::default_cpu_budget()
    );
}

#[test]
fn test_resolve_worker_count_one() {
    assert_eq!(resolve_worker_count(Some(1)), 1);
}

#[test]
fn recursive_enum_persists_partition_index_for_every_row() {
    let tmp = tempfile::TempDir::new().unwrap();
    let active_lists = Arc::new(AtomicUsize::new(0));
    let max_active_lists = Arc::new(AtomicUsize::new(0));
    let partition = fake_partition_work(7, 3, Duration::ZERO, active_lists, max_active_lists);

    let result = enumerate_single_partition(
        tmp.path(),
        "ds-recursive-partition-index",
        partition,
        &AtomicBool::new(false),
        None,
        None,
        None,
    );

    assert!(result.error.is_none());
    let conn =
        staging::open_partition_staging(tmp.path(), "ds-recursive-partition-index", 7).unwrap();
    let rows = fixtures::files(&conn).unwrap();
    let missing = rows
        .iter()
        .filter(|entry| entry.partition_index.is_none())
        .count();
    let wrong = rows
        .iter()
        .filter(|entry| entry.partition_index.is_some_and(|index| index != 7))
        .count();
    assert_eq!(missing, 0);
    assert_eq!(wrong, 0);
}

#[test]
fn ntfs_mft_stream_reads_split_runs() {
    let mut data = vec![0u8; 8192];
    data[1024..1536].fill(0xAA);
    data[4096..4608].fill(0xBB);
    let mut reader = FakeEvidenceReader::new(data);
    let mut out = vec![0u8; 1024];

    read_ntfs_mft_stream(&mut reader, 0, 512, &[(2, 1), (8, 1)], 0, &mut out).unwrap();

    assert!(out[..512].iter().all(|byte| *byte == 0xAA));
    assert!(out[512..].iter().all(|byte| *byte == 0xBB));
}

#[test]
#[ignore = "requires private Liu Yang BitLocker E01 path and recovery password"]
fn real_liuyang_bitlocker_reader_uses_mft_catalog_path() {
    let sample = std::env::var_os("FORENSICS_BITLOCKER_PRIVATE_LIUYANG_E01")
        .map(PathBuf::from)
        .expect("set FORENSICS_BITLOCKER_PRIVATE_LIUYANG_E01");
    let credential = std::env::var("FORENSICS_BITLOCKER_PRIVATE_LIUYANG_RECOVERY_PASSWORD")
        .map(Passphrase::new)
        .expect("set FORENSICS_BITLOCKER_PRIVATE_LIUYANG_RECOVERY_PASSWORD");

    let mut probe_reader = E01Reader::open(&sample).expect("open Liu Yang E01 read-only");
    let probe = evidence_access::datasource_service::detect_image_filesystem(&mut probe_reader)
        .expect("probe Liu Yang E01");
    let partition = probe
        .partitions
        .iter()
        .find(|partition| partition.index == 5)
        .expect("find Liu Yang BitLocker partition 5");

    let evidence: Box<dyn EvidenceReader> =
        Box::new(E01Reader::open(&sample).expect("reopen Liu Yang E01 read-only"));
    let mut window = PartitionWindowReader::new(
        evidence,
        partition.offset,
        (partition.length > 0).then_some(partition.length),
    )
    .expect("open Liu Yang BitLocker partition window");
    let verified = unlock_volume_with_recovery_password(&mut window, &credential)
        .expect("unlock Liu Yang BitLocker partition");
    let registry = Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default());
    registry
        .register_verified("case-liuyang", "source-liuyang", 5, verified)
        .expect("register Liu Yang BitLocker runtime");
    let plaintext = evidence_access::bitlocker_runtime::open_registered_bitlocker_volume(
        Box::new(E01Reader::open(&sample).expect("reopen Liu Yang E01 for catalog")),
        partition.offset,
        (partition.length > 0).then_some(partition.length),
        "case-liuyang",
        "source-liuyang",
        5,
        &registry,
    )
    .expect("open Liu Yang plaintext reader");

    let mut diagnostic_plaintext =
        evidence_access::bitlocker_runtime::open_registered_bitlocker_volume(
            Box::new(E01Reader::open(&sample).expect("reopen Liu Yang E01 for MFT diagnostics")),
            partition.offset,
            (partition.length > 0).then_some(partition.length),
            "case-liuyang",
            "source-liuyang",
            5,
            &registry,
        )
        .expect("open Liu Yang plaintext reader for MFT diagnostics");
    let mft = read_ntfs_mft_parameters_at(diagnostic_plaintext.as_mut(), 0)
        .expect("read Liu Yang MFT parameters");
    let run_bytes = mft
        .mft_data_runs
        .iter()
        .map(|(_, clusters)| clusters.saturating_mul(mft.cluster_size))
        .sum::<u64>();
    eprintln!(
        "Liu Yang BitLocker NTFS: partitionBytes={} mftDataBytes={} recordBytes={} totalRecords={} runs={} runBytes={}",
        partition.length,
        mft.mft_data_size,
        mft.record_size,
        mft.mft_data_size / u64::from(mft.record_size),
        mft.mft_data_runs.len(),
        run_bytes,
    );

    let temp = tempfile::TempDir::new().unwrap();
    let source =
        crate::tests::staging_support::NativeSourceFixture::new(temp.path(), "source-liuyang");
    let placeholder = crate::tests::staging_support::seed_placeholder(
        &source.conn,
        "source-liuyang",
        5,
        "Encrypted volume",
    );
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let prepared = from_reader(plaintext, 5, &cancel, None).unwrap();
    let (files, directories, _, failures) = prepared.counts();
    let mut catalog = staging::catalog_merge(&source.conn, "source-liuyang").unwrap();
    let merged = prepared
        .append(
            &mut catalog,
            "source-liuyang",
            "Partition 5 (NTFS, unlocked)",
            &cancel,
            None,
        )
        .unwrap();
    catalog.finish(&cancel).unwrap();
    let elapsed = started.elapsed();
    let rows = files + directories;
    eprintln!(
        "Liu Yang BitLocker MFT catalog: rows={rows} files={} dirs={} directoryIndexFailures={} elapsedMs={} rowsPerSec={:.0}",
        files,
        directories,
        failures,
        elapsed.as_millis(),
        rows as f64 / elapsed.as_secs_f64().max(0.001),
    );

    assert!(files > 0 && directories > 0);
    assert_eq!(merged + 1, rows);
    let entries = source.catalog_records();
    let ids: HashSet<_> = entries.iter().map(|r| r.id.as_str()).collect();
    assert!(entries
        .iter()
        .filter_map(|r| r.parent_id.as_deref())
        .all(|id| ids.contains(id)));
    let target = entries
        .iter()
        .filter(|r| !r.deleted && r.encrypted == Some(false) && r.size.is_some_and(|n| n > 0))
        .filter(|r| !r.name.starts_with('$'))
        .max_by_key(|r| r.size)
        .unwrap();
    let target_id = &target.id;
    let target_path = &target.path;
    let target_size = target.size.unwrap();
    let target_inode = target_id
        .rsplit(':')
        .next()
        .and_then(|value| value.parse::<u64>().ok())
        .expect("parse target MFT inode");
    let target_plaintext = evidence_access::bitlocker_runtime::open_registered_bitlocker_volume(
        Box::new(E01Reader::open(&sample).expect("reopen Liu Yang E01 for range reads")),
        partition.offset,
        (partition.length > 0).then_some(partition.length),
        "case-liuyang",
        "source-liuyang",
        5,
        &registry,
    )
    .expect("open Liu Yang plaintext reader for range reads");
    let target_fs = NtfsReader::open(target_plaintext, 0).expect("open target NTFS reader");
    eprintln!(
        "Liu Yang BitLocker range target: id={target_id} size={target_size} path={target_path}"
    );
    for (label, offset) in [
        ("head", 0),
        ("middle", target_size / 2),
        ("tail", target_size.saturating_sub(64 * 1024)),
    ] {
        let started = Instant::now();
        let bytes = target_fs
            .read_file_range_by_inode(target_inode, offset, 64 * 1024)
            .unwrap_or_else(|error| panic!("read {label} file range at {offset}: {error}"));
        eprintln!(
            "Liu Yang BitLocker file range: label={label} offset={offset} bytes={} elapsedMs={}",
            bytes.len(),
            started.elapsed().as_millis()
        );
        assert!(!bytes.is_empty(), "{label} file range must return bytes");
    }

    let source_files = persistence_source::repositories::FileRepo::new(&source.conn);
    let merged_roots: Vec<(String, String)> = source_files
        .find_roots(&DataSourceId("source-liuyang".into()))
        .unwrap()
        .into_iter()
        .map(|entry| (entry.id.0, entry.name))
        .collect();
    let merged_root_children = source_files
        .count_children(&domain::FileEntryId(placeholder.clone()))
        .unwrap();
    assert_eq!(
        merged_roots,
        vec![(placeholder, "Partition 5 (NTFS, unlocked)".to_string())]
    );
    assert!(merged_root_children > 0, "merged root must expose children");
}

#[test]
#[ignore = "requires FORENSICS_E01_FIXTURE real E01 sample"]
fn real_e01_ntfs_mft_parameters_include_data_runs() {
    let sample = testing::fixtures::local_e01_fixture()
        .expect("set FORENSICS_E01_FIXTURE to run real E01 MFT test");
    let mut reader = E01Reader::open(&sample).unwrap();
    let probe = evidence_access::datasource_service::detect_image_filesystem(&mut reader).unwrap();
    let ntfs = probe
        .candidates
        .iter()
        .find(|candidate| {
            matches!(
                candidate.kind,
                evidence_access::datasource_service::ImageFilesystemKind::Ntfs
            )
        })
        .expect("expected NTFS candidate");
    let partition = PartitionWork {
        // MBR fallback: use the offset-ordered index (same logic as pipeline.rs)
        index: ntfs.partition_index.unwrap_or(0),
        name: ntfs
            .partition_name
            .clone()
            .unwrap_or_else(|| "NTFS".to_string()),
        fs_kind: "ntfs".to_string(),
        strategy: PartitionEnumStrategy::NtfsDeferred(NtfsPartitionPlan {
            candidate: ntfs.clone(),
        }),
        source_path: sample,
        source_kind: domain::DataSourceKind::E01,
        volume_offset: ntfs.offset,
        reader_factory: None,
        mft_workers: 1,
    };

    let mut evidence_reader = open_partition_evidence_reader(&partition).unwrap();
    let params =
        read_ntfs_mft_parameters_at(&mut *evidence_reader, partition.volume_offset).unwrap();
    eprintln!(
        "mft cluster={} record_size={} data_size={} runs={:?}",
        params.mft_cluster,
        params.record_size,
        params.mft_data_size,
        params.mft_data_runs.iter().take(8).collect::<Vec<_>>()
    );
    assert!(
        !params.mft_data_runs.is_empty(),
        "real NTFS $MFT must expose non-resident data runs"
    );
}

#[test]
#[ignore = "requires FORENSICS_E01_FIXTURE real E01 sample"]
fn real_e01_mft_parser_keeps_windows_parent_chain() {
    let sample = testing::fixtures::local_e01_fixture()
        .expect("set FORENSICS_E01_FIXTURE to run real E01 MFT test");
    let mut reader = E01Reader::open(&sample).unwrap();
    let probe = evidence_access::datasource_service::detect_image_filesystem(&mut reader).unwrap();
    let ntfs = probe
        .candidates
        .iter()
        .find(|candidate| {
            matches!(
                candidate.kind,
                evidence_access::datasource_service::ImageFilesystemKind::Ntfs
            )
        })
        .expect("expected NTFS candidate");
    let partition = PartitionWork {
        // MBR fallback: use the offset-ordered index (same logic as pipeline.rs)
        index: ntfs.partition_index.unwrap_or(0),
        name: "NTFS".to_string(),
        fs_kind: "ntfs".to_string(),
        strategy: PartitionEnumStrategy::NtfsDeferred(NtfsPartitionPlan {
            candidate: ntfs.clone(),
        }),
        source_path: sample,
        source_kind: domain::DataSourceKind::E01,
        volume_offset: ntfs.offset,
        reader_factory: None,
        mft_workers: 1,
    };
    let mut evidence_reader = open_partition_evidence_reader(&partition).unwrap();
    let params =
        read_ntfs_mft_parameters_at(&mut *evidence_reader, partition.volume_offset).unwrap();
    let scanner = MftScanner::new(
        params.volume_offset,
        params.mft_cluster,
        params.cluster_size,
        params.record_size,
        params.bytes_per_sector,
        params.mft_data_size,
    );
    let mut buf = vec![0u8; scanner.total_records() as usize * scanner.record_size() as usize];
    read_ntfs_mft_stream(
        &mut *evidence_reader,
        params.volume_offset,
        params.cluster_size,
        &params.mft_data_runs,
        0,
        &mut buf,
    )
    .unwrap();
    let records = scanner.parse_chunk(&buf, 0, scanner.total_records());
    let windows = records
        .iter()
        .filter(|record| record.name.eq_ignore_ascii_case("Windows"))
        .take(8)
        .map(|record| {
            (
                record.record_number,
                record.parent_ref,
                record.is_dir,
                record.name.clone(),
            )
        })
        .collect::<Vec<_>>();
    let system32 = records
        .iter()
        .filter(|record| record.name.eq_ignore_ascii_case("System32"))
        .take(8)
        .map(|record| {
            (
                record.record_number,
                record.parent_ref,
                record.is_dir,
                record.name.clone(),
            )
        })
        .collect::<Vec<_>>();
    let parent_records = system32
        .iter()
        .filter_map(|(_, parent, _, _)| {
            records
                .iter()
                .find(|record| record.record_number == *parent)
                .map(|record| {
                    (
                        record.record_number,
                        record.parent_ref,
                        record.is_dir,
                        record.is_valid,
                        record.name.clone(),
                    )
                })
        })
        .collect::<Vec<_>>();
    eprintln!("Windows records: {windows:?}");
    eprintln!("System32 records: {system32:?}");
    eprintln!("System32 parent records: {parent_records:?}");
    let ntfs = NtfsReader::open(
        open_partition_evidence_reader(&partition).unwrap(),
        ntfs.offset,
    )
    .unwrap();
    let root_entries = ntfs
        .list_directory_entries_with_sequence_by_inode(5)
        .unwrap();
    let windows_record = root_entries
        .iter()
        .find(|(entry, _)| entry.name.eq_ignore_ascii_case("Windows") && entry.is_dir)
        .map(|(entry, _)| entry.mft_ref)
        .expect("root index must expose Windows directory");
    assert!(
        system32
            .iter()
            .any(|(_, parent, is_dir, _)| *parent == windows_record && *is_dir),
        "expected System32 directory under Windows record {windows_record}"
    );
}

#[test]
fn parallel_enum_respects_max_workers() {
    let tmp = tempfile::TempDir::new().unwrap();
    let active_lists = Arc::new(AtomicUsize::new(0));
    let max_active_lists = Arc::new(AtomicUsize::new(0));
    let partitions = (0..4)
        .map(|index| {
            fake_partition_work(
                index,
                1,
                Duration::from_millis(25),
                active_lists.clone(),
                max_active_lists.clone(),
            )
        })
        .collect();

    let results = enumerate_partitions_parallel(
        tmp.path(),
        &DataSourceId("ds-max-workers".to_string()),
        partitions,
        1,
        Arc::new(AtomicBool::new(false)),
        None,
        &|_, _, _| {},
    )
    .unwrap();

    assert_eq!(results.len(), 4);
    assert!(results.iter().all(|result| result.error.is_none()));
    assert_eq!(max_active_lists.load(Ordering::SeqCst), 1);
}

#[test]
fn parallel_enum_serializes_e01_partition_reads() {
    let tmp = tempfile::TempDir::new().unwrap();
    let active_lists = Arc::new(AtomicUsize::new(0));
    let max_active_lists = Arc::new(AtomicUsize::new(0));
    let partitions = (0..3)
        .map(|index| {
            let mut work = fake_partition_work(
                index,
                1,
                Duration::from_millis(20),
                active_lists.clone(),
                max_active_lists.clone(),
            );
            work.source_kind = domain::DataSourceKind::E01;
            work.source_path = PathBuf::from("shared-serial.e01");
            work
        })
        .collect();

    let results = enumerate_partitions_parallel(
        tmp.path(),
        &DataSourceId("ds-e01-serial".to_string()),
        partitions,
        4,
        Arc::new(AtomicBool::new(false)),
        None,
        &|_, _, _| {},
    )
    .unwrap();

    assert_eq!(results.len(), 3);
    assert!(results.iter().all(|result| result.error.is_none()));
    assert_eq!(max_active_lists.load(Ordering::SeqCst), 1);
}

#[test]
fn parallel_enum_returns_results_in_partition_order() {
    let tmp = tempfile::TempDir::new().unwrap();
    let active_lists = Arc::new(AtomicUsize::new(0));
    let max_active_lists = Arc::new(AtomicUsize::new(0));
    let partitions = vec![
        fake_partition_work(
            2,
            1,
            Duration::ZERO,
            active_lists.clone(),
            max_active_lists.clone(),
        ),
        fake_partition_work(
            0,
            1,
            Duration::from_millis(30),
            active_lists.clone(),
            max_active_lists.clone(),
        ),
        fake_partition_work(
            1,
            1,
            Duration::from_millis(5),
            active_lists,
            max_active_lists,
        ),
    ];

    let results = enumerate_partitions_parallel(
        tmp.path(),
        &DataSourceId("ds-result-order".to_string()),
        partitions,
        3,
        Arc::new(AtomicBool::new(false)),
        None,
        &|_, _, _| {},
    )
    .unwrap();

    assert_eq!(
        results
            .iter()
            .map(|result| result.index)
            .collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
}

#[test]
fn parallel_enum_uses_external_cancel_token() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_for_thread = cancel.clone();
    let active_lists = Arc::new(AtomicUsize::new(0));
    let max_active_lists = Arc::new(AtomicUsize::new(0));
    let partitions = vec![fake_partition_work(
        0,
        10,
        Duration::from_millis(75),
        active_lists,
        max_active_lists,
    )];

    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(10));
        cancel_for_thread.store(true, Ordering::Relaxed);
    });

    let results = enumerate_partitions_parallel(
        tmp.path(),
        &DataSourceId("ds-cancel".to_string()),
        partitions,
        1,
        cancel,
        None,
        &|_, _, _| {},
    )
    .unwrap();
    canceller.join().unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].file_count, 0);
    assert_eq!(
        results[0].error.as_ref().unwrap().category(),
        ErrorCategory::Cancelled
    );
}

#[test]
fn parallel_enum_cancel_leaves_unstarted_partitions_without_failure_results() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_for_thread = cancel.clone();
    let active_lists = Arc::new(AtomicUsize::new(0));
    let max_active_lists = Arc::new(AtomicUsize::new(0));
    let partitions = (0..3)
        .map(|index| {
            fake_partition_work(
                index,
                10,
                Duration::from_millis(75),
                active_lists.clone(),
                max_active_lists.clone(),
            )
        })
        .collect();

    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(10));
        cancel_for_thread.store(true, Ordering::Relaxed);
    });

    let results = enumerate_partitions_parallel(
        tmp.path(),
        &DataSourceId("ds-cancel-pending".to_string()),
        partitions,
        1,
        cancel,
        None,
        &|_, _, _| {},
    )
    .unwrap();
    canceller.join().unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].index, 0);
    assert_eq!(
        results[0].error.as_ref().unwrap().category(),
        ErrorCategory::Cancelled
    );
}

#[test]
fn recursive_enum_cancel_rolls_back_current_staging_transaction() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cancel = AtomicBool::new(false);
    let progress_seen = AtomicUsize::new(0);
    let active_lists = Arc::new(AtomicUsize::new(0));
    let max_active_lists = Arc::new(AtomicUsize::new(0));
    let partition = fake_partition_work(0, 5_001, Duration::ZERO, active_lists, max_active_lists);

    let result = enumerate_single_partition(
        tmp.path(),
        "ds-cancel-rollback",
        partition,
        &cancel,
        None,
        Some(&|_, _| {
            progress_seen.fetch_add(1, Ordering::SeqCst);
            cancel.store(true, Ordering::Relaxed);
        }),
        None,
    );

    assert_eq!(
        result.error.as_ref().unwrap().category(),
        ErrorCategory::Cancelled
    );
    assert!(progress_seen.load(Ordering::SeqCst) > 0);
    let conn = staging::open_partition_staging(tmp.path(), "ds-cancel-rollback", 0).unwrap();
    assert_eq!(StagingRepo::staging_db_row_count(&conn).unwrap(), 0);
    assert_eq!(
        staging::get_staging_meta(&conn, "status")
            .unwrap()
            .as_deref(),
        Some("failed")
    );
}

#[test]
fn progress_backpressure_does_not_block_worker() {
    let tmp = tempfile::TempDir::new().unwrap();
    let started = Instant::now();
    let progress_events = Arc::new(AtomicUsize::new(0));
    let progress_events_for_cb = progress_events.clone();

    let results = enumerate_partitions_parallel(
        tmp.path(),
        &DataSourceId("ds-progress-backpressure".to_string()),
        fake_partitions(1, 10_000, Duration::ZERO),
        1,
        Arc::new(AtomicBool::new(false)),
        None,
        &|_, _, _| {
            progress_events_for_cb.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(2));
        },
    )
    .unwrap();

    assert_eq!(results.len(), 1);
    assert!(results[0].error.is_none());
    assert!(progress_events.load(Ordering::SeqCst) > 0);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "progress backpressure blocked enumeration for {:?}",
        started.elapsed()
    );
}

#[test]
fn single_partition_emits_entry_progress() {
    let tmp = tempfile::TempDir::new().unwrap();
    let progress = Arc::new(Mutex::new(Vec::<(u32, String)>::new()));
    let progress_for_cb = progress.clone();

    let results = enumerate_partitions_parallel(
        tmp.path(),
        &DataSourceId("ds-single-heartbeat".to_string()),
        fake_partitions(1, 10_000, Duration::ZERO),
        4,
        Arc::new(AtomicBool::new(false)),
        None,
        &|_, pct, detail| {
            progress_for_cb
                .lock()
                .unwrap()
                .push((pct, detail.to_string()));
        },
    )
    .unwrap();

    assert_eq!(results.len(), 1);
    assert!(results[0].error.is_none());
    let progress = progress.lock().unwrap_or_else(|e| e.into_inner());
    assert!(progress.iter().any(|(pct, detail)| {
        *pct > 0 && *pct < 100 && detail.starts_with("Partition 0:") && detail.ends_with("entries")
    }));
}

#[test]
fn test_staging_db_insert_and_count() {
    let mut conn = fixtures::in_memory().unwrap();

    conn.with_deferred_tx(|tx| -> persistence_sqlite::DbResult<()> {
        for i in 0..5 {
            fixtures::insert_file(
                tx,
                &fixtures::StagingFile::new(
                    format!("f{i}"),
                    "ds-1",
                    format!("/test/file{i}.txt"),
                    format!("file{i}.txt"),
                    domain::EntryType::File,
                ),
            )?;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(fixtures::file_count(&conn).unwrap(), 5);
}

#[test]
fn test_staging_db_preserves_data() {
    let conn = fixtures::in_memory().unwrap();

    let mut expected = fixtures::StagingFile::new(
        "data-test",
        "ds-x",
        "/root/doc.pdf",
        "doc.pdf",
        domain::EntryType::File,
    );
    expected.parent_id = Some("parent-1".into());
    expected.size = Some(4096);
    expected.ext = Some("pdf".into());
    fixtures::insert_file(&conn, &expected).unwrap();

    let actual = fixtures::file(&conn, "data-test").unwrap().unwrap();
    assert_eq!(actual.path, "/root/doc.pdf");
    assert_eq!(actual.name, "doc.pdf");
    assert_eq!(actual.entry_type, domain::EntryType::File);
    assert_eq!(actual, expected);
}
