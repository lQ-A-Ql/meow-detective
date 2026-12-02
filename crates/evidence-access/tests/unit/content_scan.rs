use super::*;
use crate::source_runtime::content::{capture_factory, capture_from_factory_with_workers, scan};
use domain::DataSourceKind;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::{
    fs::File,
    io::{Read, Write},
};

#[path = "../support/isolated_process.rs"]
mod isolated_process;

fn workspace() -> tempfile::TempDir {
    let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-content-scan");
    std::fs::create_dir_all(&parent).unwrap();
    tempfile::tempdir_in(parent).unwrap()
}

#[test]
fn real_readers_run_at_least_four_lanes_and_accept_more_than_twelve() {
    let directory = workspace();
    let path = directory.path().join("content.raw");
    let oracle = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/mdraid/oracle.bin"),
    )
    .unwrap();
    let mut file = File::create(&path).unwrap();
    for _ in 0..128 {
        file.write_all(&oracle).unwrap();
    }
    drop(file);
    let factory = crate::source_runtime::open_factory(&path, &DataSourceKind::Raw).unwrap();
    let independent = crate::hash_service::HashService::sha256_file(&path).unwrap();
    let mut signatures = Vec::new();
    for requested in [4, 24] {
        let result = scan::scan(&factory, None, &AtomicBool::new(false), requested).unwrap();
        assert_eq!(result.workers, requested);
        eprintln!(
            "content workers: requested={requested} actual={} peak_readers={}",
            result.workers, result.peak_readers
        );
        assert!(
            result.peak_readers >= 4,
            "observed peak readers {}",
            result.peak_readers
        );
        assert_eq!(result.digest, independent);
        assert_eq!(result.chunks.len(), 32);
        signatures.push(result.chunks);
    }
    assert_eq!(signatures[0], signatures[1]);
    assert!(matches!(
        scan::scan(&factory, None, &AtomicBool::new(false), 0),
        Err(ContentError::InvalidWorkerCount)
    ));
}

#[test]
fn single_worker_raw_capture_matches_every_chunk_with_one_available_cpu() {
    if isolated_process::run_in_child(
        "source_runtime::content::scan::tests::single_worker_raw_capture_matches_every_chunk_with_one_available_cpu",
        &[],
    ) {
        return;
    }
    let directory = workspace();
    let path = directory.path().join("single.raw");
    let oracle = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/mdraid/oracle.bin"),
    )
    .unwrap();
    let mut bytes = oracle.repeat(9);
    bytes.truncate(2 * CONTENT_CHUNK_BYTES + 257);
    std::fs::write(&path, &bytes).unwrap();
    let factory = crate::source_runtime::open_factory(&path, &DataSourceKind::Raw).unwrap();
    let pool = source_kernel::resource_budget::global_pool();
    let before = pool.snapshot().0;
    let occupied = pool
        .acquire(
            source_kernel::resource_budget::Resources {
                cpu: pool.limits().cpu - 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(pool.available().cpu, 1);
    let expected = crate::hash_service::HashService::sha256_file(&path).unwrap();
    let chunks = bytes
        .chunks(CONTENT_CHUNK_BYTES)
        .map(|chunk| hex::encode(Sha256::digest(chunk)))
        .collect::<Vec<_>>();
    assert_eq!(chunks.len(), 3);
    for workers in [1, 2, 3] {
        let scanned = scan::scan(&factory, None, &AtomicBool::new(false), workers).unwrap();
        assert_eq!(scanned.workers, workers);
        assert!((1..=workers).contains(&scanned.peak_readers));
        assert_eq!(scanned.digest, expected);
        assert_eq!(scanned.chunks, chunks);
        assert_eq!(
            scanned.telemetry.completed_frames.load(Ordering::Relaxed),
            3
        );
        assert_eq!(
            scanned.telemetry.logical_read_bytes.load(Ordering::Relaxed),
            bytes.len() as u64
        );
    }
    let work_pool = source_kernel::resource_budget::ResourcePool::new(
        source_kernel::resource_budget::Resources {
            bytes: 32 * 1024 * 1024,
            readers: 1,
            handles: 1,
            ..Default::default()
        },
    );
    factory.bind_reader_scope(Arc::new(
        source_kernel::source_runtime::resources::WorkspaceAdmission(work_pool.clone()),
    ));
    let identity = capture_from_factory_with_workers(
        &path,
        &DataSourceKind::Raw,
        &factory,
        &AtomicBool::new(false),
        1,
    )
    .unwrap();
    identity.validate().unwrap();
    assert_eq!(identity.source_kind, DataSourceKind::Raw);
    assert_eq!(
        identity.source_path,
        path.canonicalize().unwrap().to_string_lossy()
    );
    assert_eq!(identity.logical_size, bytes.len() as u64);
    assert_eq!(identity.logical_sha256, expected);
    assert_eq!(identity.chunk_sha256, chunks);
    assert_eq!(work_pool.snapshot().0.bytes, 0);
    assert!(work_pool.snapshot().1.bytes >= 4 * CONTENT_CHUNK_BYTES as u64);
    identity
        .verify_factory_with_workers(&factory, &AtomicBool::new(false), 1)
        .unwrap();
    assert_eq!(work_pool.snapshot().0.bytes, 0);
    assert!(matches!(
        capture_from_factory_with_workers(
            &path,
            &DataSourceKind::Raw,
            &factory,
            &AtomicBool::new(false),
            0
        ),
        Err(ContentError::InvalidWorkerCount)
    ));
    std::fs::write(&path, b"changed RAW bytes").unwrap();
    assert!(matches!(
        capture_from_factory_with_workers(
            &path,
            &DataSourceKind::Raw,
            &factory,
            &AtomicBool::new(false),
            1
        ),
        Err(ContentError::Io(error)) if error.kind() == std::io::ErrorKind::InvalidData
    ));
    drop(occupied);
    assert_eq!(pool.snapshot().0, before);
}

#[test]
fn native_e01_single_worker_capture_preserves_digest_chunks_and_cancellation() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let factory = crate::source_runtime::open_factory(&path, &DataSourceKind::E01).unwrap();
    let mut reader = image_e01::E01Reader::open(&path).unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    let scanned = scan::scan(&factory, None, &AtomicBool::new(false), 1).unwrap();
    assert_eq!(scanned.workers, 1);
    assert_eq!(scanned.peak_readers, 1);
    let identity = capture_from_factory_with_workers(
        &path,
        &DataSourceKind::E01,
        &factory,
        &AtomicBool::new(false),
        1,
    )
    .unwrap();
    identity.validate().unwrap();
    assert_eq!(identity.source_kind, DataSourceKind::E01);
    assert_eq!(identity.logical_size, bytes.len() as u64);
    assert_eq!(identity.logical_sha256, hex::encode(Sha256::digest(&bytes)));
    assert_eq!(identity.logical_sha256, scanned.digest);
    assert_eq!(identity.chunk_sha256, scanned.chunks);
    assert_eq!(
        identity.chunk_sha256,
        bytes
            .chunks(CONTENT_CHUNK_BYTES)
            .map(|chunk| hex::encode(Sha256::digest(chunk)))
            .collect::<Vec<_>>()
    );
    identity
        .verify_factory_with_workers(&factory, &AtomicBool::new(false), 1)
        .unwrap();
    let mut changed = identity.clone();
    *changed.chunk_sha256.last_mut().unwrap() = "0".repeat(64);
    assert!(matches!(
        changed.verify_factory_with_workers(&factory, &AtomicBool::new(false), 1),
        Err(ContentError::Changed)
    ));
    assert!(matches!(
        capture_from_factory_with_workers(
            &path,
            &DataSourceKind::E01,
            &factory,
            &AtomicBool::new(true),
            1
        ),
        Err(ContentError::Cancelled)
    ));
    let mut invalid = identity;
    invalid.chunk_sha256.pop();
    assert!(matches!(
        invalid.verify_factory_with_workers(&factory, &AtomicBool::new(false), 1),
        Err(ContentError::InvalidIdentity)
    ));
}

#[test]
fn single_worker_e01_scan_cancels_during_cpu_admission_and_releases_resources() {
    if isolated_process::run_in_child(
        "source_runtime::content::scan::tests::single_worker_e01_scan_cancels_during_cpu_admission_and_releases_resources",
        &[],
    ) {
        return;
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let factory = crate::source_runtime::open_factory(&path, &DataSourceKind::E01).unwrap();
    let pool = source_kernel::resource_budget::global_pool();
    let before = pool.snapshot().0;
    let occupied = pool
        .acquire(
            source_kernel::resource_budget::Resources {
                cpu: pool.limits().cpu,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let mut pending = [0; 3];
            while pending == [0; 3] && std::time::Instant::now() < deadline {
                pending = source_kernel::source_runtime::work_admission::global_admission()
                    .pending()
                    .unwrap();
                std::thread::yield_now();
            }
            cancel.store(true, Ordering::Release);
            assert_ne!(
                pending, [0; 3],
                "real E01 scan did not request CPU admission"
            );
        });
        assert!(matches!(
            capture_from_factory_with_workers(&path, &DataSourceKind::E01, &factory, &cancel, 1),
            Err(ContentError::Cancelled)
        ));
    });
    drop(occupied);
    assert_eq!(pool.snapshot().0, before);
    let identity = capture_from_factory_with_workers(
        &path,
        &DataSourceKind::E01,
        &factory,
        &AtomicBool::new(false),
        1,
    )
    .unwrap();
    identity.validate().unwrap();
    assert_eq!(pool.snapshot().0, before);
}

#[test]
#[ignore = "requires FORENSICS_PVE_CLUSTER_ROOT private E01 sample; reads a bounded 64 MiB prefix"]
fn private_e01_four_and_sixteen_workers_match_independent_prefix_digest() {
    use evidence_core::{EvidenceReaderFactory, ReaderCapabilities};
    struct Prefix(evidence_core::SharedReaderFactory);
    impl EvidenceReaderFactory for Prefix {
        fn open_reader(&self) -> std::io::Result<Box<dyn EvidenceReader>> {
            Ok(Box::new(evidence_core::PartitionWindowReader::new(
                self.0.open_reader()?,
                0,
                Some(self.logical_size()),
            )?))
        }
        fn logical_size(&self) -> u64 {
            self.0.logical_size().min(64 * 1024 * 1024)
        }
        fn preferred_read_granularity(&self) -> usize {
            self.0.preferred_read_granularity()
        }
        fn capabilities(&self) -> ReaderCapabilities {
            self.0.capabilities()
        }
        fn validate_snapshot(&self) -> std::io::Result<()> {
            self.0.validate_snapshot()
        }
    }
    let root = std::path::PathBuf::from(
        std::env::var_os("FORENSICS_PVE_CLUSTER_ROOT").expect("set private collection root"),
    );
    let path = root.join("server01/server01-disk01.E01");
    let inner = crate::source_runtime::open_factory(&path, &DataSourceKind::E01).unwrap();
    let factory: SharedReaderFactory = Arc::new(Prefix(inner));
    let mut independent = image_e01::E01Reader::open(&path)
        .unwrap()
        .take(factory.logical_size());
    let expected = crate::hash_service::HashService::sha256_reader(&mut independent).unwrap();
    for requested in [4, 16] {
        let started = std::time::Instant::now();
        let result = scan::scan(&factory, None, &AtomicBool::new(false), requested).unwrap();
        eprintln!(
            "private E01 bounded scan: bytes={} workers={} peak_readers={} elapsed_ms={}",
            result.size,
            result.workers,
            result.peak_readers,
            started.elapsed().as_millis()
        );
        assert_eq!(result.workers, requested);
        assert!(result.peak_readers >= 4);
        assert_eq!(result.digest, expected);
    }
}

#[test]
fn native_compressed_e01_parallel_scan_preserves_order_and_corruption_rejection() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let mut source = image_e01::E01Reader::open(&fixture).unwrap();
    let mut bytes = Vec::new();
    source.read_to_end(&mut bytes).unwrap();
    let factory = crate::source_runtime::open_factory(&fixture, &DataSourceKind::E01).unwrap();
    let result = scan::scan(&factory, None, &AtomicBool::new(false), 4).unwrap();
    assert_eq!(result.digest, hex::encode(Sha256::digest(&bytes)));
    let mut identity = capture_factory(
        &fixture,
        &DataSourceKind::E01,
        &factory,
        &AtomicBool::new(false),
    )
    .unwrap();
    identity
        .verify_factory(&factory, &AtomicBool::new(false))
        .unwrap();
    identity.chunk_sha256[0] = "0".repeat(64);
    assert!(matches!(
        identity.verify_factory(&factory, &AtomicBool::new(false)),
        Err(ContentError::Changed)
    ));
    assert!(matches!(
        scan::scan(&factory, None, &AtomicBool::new(true), 4),
        Err(ContentError::Cancelled)
    ));
}

#[test]
fn running_parallel_scan_cancels_and_releases_all_reader_and_buffer_permits() {
    if isolated_process::run_in_child(
        "source_runtime::content::scan::tests::running_parallel_scan_cancels_and_releases_all_reader_and_buffer_permits",
        &[],
    ) {
        return;
    }
    let directory = workspace();
    let path = directory.path().join("cancel.raw");
    File::create(&path)
        .unwrap()
        .set_len(512 * 1024 * 1024)
        .unwrap();
    let factory = crate::source_runtime::open_factory(&path, &DataSourceKind::Raw).unwrap();
    let before = source_kernel::resource_budget::global_pool().snapshot().0;
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(25));
            cancel.store(true, Ordering::Release);
        });
        assert!(matches!(
            scan::scan(&factory, None, &cancel, 4),
            Err(ContentError::Cancelled)
        ));
    });
    assert_eq!(
        source_kernel::resource_budget::global_pool().snapshot().0,
        before
    );
}

#[test]
#[ignore = "requires FORENSICS_PVE_CLUSTER_ROOT; bounded 2 GiB E01 stage profile"]
fn private_pve_content_stage_profile() {
    use evidence_core::{EvidenceReaderFactory, ReaderCapabilities};
    struct Prefix(SharedReaderFactory);
    impl EvidenceReaderFactory for Prefix {
        fn open_reader(&self) -> std::io::Result<Box<dyn EvidenceReader>> {
            Ok(Box::new(evidence_core::PartitionWindowReader::new(
                self.0.open_reader()?,
                0,
                Some(self.logical_size()),
            )?))
        }
        fn logical_size(&self) -> u64 {
            self.0.logical_size().min(2 * 1024 * 1024 * 1024)
        }
        fn preferred_read_granularity(&self) -> usize {
            self.0.preferred_read_granularity()
        }
        fn capabilities(&self) -> ReaderCapabilities {
            self.0.capabilities()
        }
        fn validate_snapshot(&self) -> std::io::Result<()> {
            self.0.validate_snapshot()
        }
    }
    let _logging = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .finish(),
    );
    let root = std::path::PathBuf::from(
        std::env::var_os("FORENSICS_PVE_CLUSTER_ROOT").expect("set private collection root"),
    );
    let path = root.join("server03/server03-disk02.E01");
    let inner = crate::source_runtime::open_factory(&path, &DataSourceKind::E01).unwrap();
    let factory: SharedReaderFactory = Arc::new(Prefix(inner.clone()));
    let mut independent = image_e01::E01Reader::open(&path)
        .unwrap()
        .without_chunk_cache();
    let native_chunk_bytes = independent.preferred_read_granularity() as u64;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; CONTENT_CHUNK_BYTES];
    for _ in 0..factory.logical_size() / CONTENT_CHUNK_BYTES as u64 {
        independent.read_exact(&mut buffer).unwrap();
        digest.update(&buffer);
    }
    let expected = hex::encode(digest.finalize());
    {
        let factory: SharedReaderFactory = Arc::new(Prefix(inner.clone()));
        for workers in [4, 16] {
            let result = scan::scan(&factory, None, &AtomicBool::new(false), workers).unwrap();
            eprintln!(
                "profile workers={workers} digest={} metrics={:?}",
                result.digest, result.telemetry
            );
            assert_eq!(result.digest, expected);
            assert_eq!(
                result.telemetry.logical_read_bytes.load(Ordering::Relaxed),
                result.size
            );
            assert_eq!(
                result.telemetry.reader.lock().unwrap().stored_reads,
                result.size.div_ceil(native_chunk_bytes)
            );
        }
    }
}
