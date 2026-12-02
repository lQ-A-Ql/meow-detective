use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use domain::structure::{
    AcquisitionId, AddressSpace, BackingVersionRef, ByteRange, ReadPriority, ResourceKind,
    SourceCaptureRef, SourceRevisionRef, StructureResourcePolicy, TargetFailure,
};
use evidence_core::EvidenceReader;
use source_kernel::{
    resource_budget::{global_pool, ResourceError, Resources, GLOBAL_BYTES, MIB},
    source_runtime::leaf_schedule::{
        ConsumerTarget, GoalId, HostIoDomainId, LeafConsumer, LeafReadIdentity, LeafReadKey,
    },
};
use structure_runtime::structure_runtime::run_resources::RunResources;

static GATE: Mutex<()> = Mutex::new(());

fn policy() -> StructureResourcePolicy {
    StructureResourcePolicy {
        bytes: GLOBAL_BYTES,
        readers: 1,
        handles: 64,
        cpu: 1,
        io_domains: 1,
        priority: ReadPriority::Normal,
        deadline_unix_ms: None,
        active_work_items: 8,
        page_rows: 64,
        page_bytes: MIB,
    }
}

fn input() -> (tempfile::TempDir, PathBuf, Vec<u8>) {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-run-resources");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let path = root.path().join("evidence.raw");
    let bytes = (0..8192)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    std::fs::write(&path, &bytes).unwrap();
    (root, path, bytes)
}

fn factory(
    run: &RunResources,
    path: &std::path::Path,
    cancel: &Arc<AtomicBool>,
) -> evidence_core::SharedReaderFactory {
    let _scope = run.enter();
    let factory = evidence_access::source_runtime::open_factory_with_cancel(
        path,
        &domain::DataSourceKind::Raw,
        cancel,
    )
    .unwrap();
    factory.bind_reader_scope(run.reader_scope(cancel));
    factory
}

fn e01_input() -> (tempfile::TempDir, PathBuf, String) {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-run-resources");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let path = root.path().join("evidence.E01");
    std::fs::copy(testing::fixtures::tiny_e01_image(), &path).unwrap();
    (root, path, uuid::Uuid::new_v4().to_string())
}

fn e01_factory(
    run: &RunResources,
    path: &std::path::Path,
    cancel: &Arc<AtomicBool>,
    case: &str,
) -> evidence_core::SharedReaderFactory {
    let _scope = run.enter();
    let factory = evidence_access::source_runtime::open_factory_for_case(
        path,
        &domain::DataSourceKind::E01,
        cancel,
        case,
    )
    .unwrap();
    factory.bind_reader_scope(run.reader_scope(cancel));
    factory
}

#[test]
fn actual_raw_readers_hold_run_and_global_resources_until_the_final_reader_drops() {
    let _gate = GATE.lock().unwrap();
    let (_root, path, expected) = input();
    let baseline = global_pool().snapshot().0;
    let cancel = Arc::new(AtomicBool::new(false));
    let run = RunResources::new(&policy()).unwrap();
    let pool = run.pool();
    let factory = factory(&run, &path, &cancel);
    assert!(pool.snapshot().0.metadata > 0);
    let mut reader = factory.open_reader().unwrap();
    assert_eq!(pool.snapshot().0.readers, 1);
    assert_eq!(pool.snapshot().0.handles, 1);
    assert_eq!(global_pool().snapshot().0.readers, baseline.readers + 1);
    assert!(
        matches!(factory.open_reader(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
    );
    let mut actual = Vec::new();
    reader.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(reader.read_metrics().stored_bytes, expected.len() as u64);
    assert!(reader.read_metrics().stored_reads > 0);
    drop(run);
    assert!(!pool.active());
    assert_eq!(pool.snapshot().0.readers, 1);
    assert_eq!(global_pool().snapshot().0.readers, baseline.readers + 1);
    assert!(
        matches!(factory.open_reader_with_cancel(&cancel), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(!cancel.load(Ordering::Acquire));
    assert_eq!(pool.snapshot().0.readers, 1);
    drop(factory);
    drop(reader);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(global_pool().snapshot().0, baseline);
}

#[test]
fn cached_e01_preview_after_run_completion_keeps_borrowed_import_permits_until_release() {
    let _gate = GATE.lock().unwrap();
    let (_root, path, case) = e01_input();
    let baseline = global_pool().snapshot().0;
    let cancel = Arc::new(AtomicBool::new(false));
    let run = RunResources::new(&policy()).unwrap();
    let pool = run.pool();
    let factory = e01_factory(&run, &path, &cancel, &case);
    let mut imported = factory.open_reader().unwrap();
    let mut expected = Vec::new();
    imported.read_to_end(&mut expected).unwrap();
    assert_eq!(expected.len(), 8 * 512);
    assert_eq!(&expected[..12], b"FWB-TINY-E01");
    let imported_charge = pool.snapshot().0;
    assert_eq!(imported_charge.readers, 1);
    assert!(imported_charge.metadata > 0);
    drop(run);
    assert!(!pool.active());
    assert!(!factory.reader_scope().unwrap().active());
    assert!(
        matches!(factory.open_reader_with_cancel(&cancel), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(!cancel.load(Ordering::Acquire));
    let metadata = global_pool().snapshot().0.metadata;
    let mut preview =
        source_kernel::e01_reader_cache::open_e01_reader_cached(&path, &case).unwrap();
    assert_eq!(global_pool().snapshot().0.metadata, metadata);
    assert_eq!(global_pool().snapshot().0.readers, baseline.readers + 2);
    assert_eq!(pool.snapshot().0, imported_charge);
    assert!(
        matches!(imported.reserve_work(MIB), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    let preview_work = preview.reserve_work(MIB).unwrap().unwrap();
    assert_eq!(pool.snapshot().0, imported_charge);
    drop(preview_work);
    let mut actual = Vec::new();
    preview.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    imported.seek(SeekFrom::Start(0)).unwrap();
    actual.clear();
    imported.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    source_kernel::e01_reader_cache::clear_e01_reader_cache_for_case(&case);
    drop(factory);
    assert_eq!(pool.snapshot().0.readers, 1);
    drop(imported);
    assert_eq!(pool.snapshot().0.readers, 0);
    assert!(pool.snapshot().0.metadata > 0);
    drop(preview);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(global_pool().snapshot().0, baseline);
}

#[test]
fn cancelled_e01_factory_keeps_its_route_while_new_preview_binds_the_current_run() {
    let _gate = GATE.lock().unwrap();
    let (_root, path, case) = e01_input();
    let baseline = global_pool().snapshot().0;
    let cancel = Arc::new(AtomicBool::new(false));
    let run = RunResources::new(&policy()).unwrap();
    let pool = run.pool();
    let factory = e01_factory(&run, &path, &cancel, &case);
    let mut imported = factory.open_reader().unwrap();
    let mut expected = Vec::new();
    imported.read_to_end(&mut expected).unwrap();
    assert_eq!(expected.len(), 8 * 512);
    assert_eq!(&expected[..12], b"FWB-TINY-E01");
    cancel.store(true, Ordering::Release);
    assert!(!factory.reader_scope().unwrap().active());
    assert!(
        matches!(factory.open_reader(), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(
        matches!(imported.reserve_work(MIB), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    let imported_charge = pool.snapshot().0;
    let mut preview_policy = policy();
    preview_policy.bytes = 64 * MIB;
    preview_policy.handles = 2;
    let preview_run = RunResources::new(&preview_policy).unwrap();
    let preview_pool = preview_run.pool();
    let routing = preview_run.enter();
    let mut preview =
        source_kernel::e01_reader_cache::open_e01_reader_cached(&path, &case).unwrap();
    assert_eq!(preview_pool.snapshot().0.readers, 1);
    assert_eq!(preview_pool.snapshot().0.handles, 1);
    assert_eq!(preview_pool.snapshot().0.metadata, 0);
    assert_eq!(pool.snapshot().0, imported_charge);
    assert!(matches!(
        source_kernel::e01_reader_cache::open_e01_reader_cached(&path, &case),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
    ));
    drop(routing);
    drop(preview_run);
    assert!(!preview_pool.active());
    assert!(
        matches!(preview.reserve_work(MIB), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    let mut actual = Vec::new();
    preview.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    assert!(
        matches!(factory.open_reader(), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    source_kernel::e01_reader_cache::clear_e01_reader_cache_for_case(&case);
    drop(preview);
    assert_eq!(preview_pool.snapshot().0, Resources::default());
    drop(imported);
    drop(factory);
    drop(run);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(global_pool().snapshot().0, baseline);
}

#[test]
fn a_real_waiting_reader_observes_the_shared_cancel_and_releases_all_reservations() {
    let _gate = GATE.lock().unwrap();
    let (_root, path, _) = input();
    let baseline = global_pool().snapshot().0;
    let cancel = Arc::new(AtomicBool::new(false));
    let run = RunResources::new(&policy()).unwrap();
    let pool = run.pool();
    let factory = factory(&run, &path, &cancel);
    let first = factory.open_reader().unwrap();
    let (started, waiting) = std::sync::mpsc::sync_channel(1);
    std::thread::scope(|scope| {
        let worker_factory = Arc::clone(&factory);
        let token = Arc::clone(&cancel);
        let worker = scope.spawn(move || {
            assert!(
                matches!(worker_factory.open_reader(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
            );
            started.send(()).unwrap();
            worker_factory.open_reader_with_cancel(&token)
        });
        waiting
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        cancel.store(true, Ordering::Release);
        assert!(
            matches!(worker.join().unwrap(), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
        );
    });
    assert!(
        matches!(factory.open_reader(), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    drop(first);
    drop(factory);
    drop(run);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(global_pool().snapshot().0, baseline);
}

#[test]
fn explicit_memory_policy_rejects_the_real_raw_parser_before_any_reservation_is_retained() {
    let _gate = GATE.lock().unwrap();
    let (_root, path, _) = input();
    let mut policy = policy();
    policy.bytes = 64 * MIB;
    let run = RunResources::new(&policy).unwrap();
    let _scope = run.enter();
    let result = evidence_access::source_runtime::open_factory_with_cancel(
        &path,
        &domain::DataSourceKind::Raw,
        &AtomicBool::new(false),
    );
    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("the native RAW parser exceeds the explicit run budget"),
    };
    assert_eq!(error.kind(), std::io::ErrorKind::OutOfMemory);
    assert!(matches!(
        error.get_ref().unwrap().downcast_ref::<ResourceError>(),
        Some(ResourceError::Limit {
            resource: ResourceKind::Bytes,
            required,
            limit,
        }) if *required == 384 * MIB && *limit == policy.bytes
    ));
    let failure = structure_runtime::structure_runtime::classify_input_error(&error).unwrap();
    assert_eq!(
        failure,
        TargetFailure::ResourceLimit {
            resource: ResourceKind::Bytes,
            required: 384 * MIB,
            limit: policy.bytes,
        }
    );
    failure.validate().unwrap();
    let wrapped = std::io::Error::other(
        source_kernel::source_runtime::leaf_cache::LeafCacheError::Io(Arc::new(error)),
    );
    assert_eq!(
        structure_runtime::structure_runtime::classify_input_error(&wrapped),
        Some(failure)
    );
    assert_eq!(run.pool().snapshot().0, Resources::default());
}

#[test]
fn content_scan_inherits_the_run_pool_and_finishes_with_one_reader_and_one_cpu() {
    let _gate = GATE.lock().unwrap();
    let (_root, path, _) = input();
    let bytes = (0..3 * evidence_access::source_runtime::content::CONTENT_CHUNK_BYTES + 257)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    std::fs::write(&path, &bytes).unwrap();
    let baseline = global_pool().snapshot().0;
    let cancel = Arc::new(AtomicBool::new(false));
    let run = RunResources::new(&policy()).unwrap();
    let pool = run.pool();
    let routing = run.enter();
    let factory = factory(&run, &path, &cancel);
    let content = evidence_access::source_runtime::content::capture_from_factory_with_workers(
        &path,
        &domain::DataSourceKind::Raw,
        &factory,
        &cancel,
        2,
    )
    .unwrap();
    content.validate().unwrap();
    assert_eq!(content.logical_size, bytes.len() as u64);
    assert_eq!(
        content.logical_sha256,
        infrastructure::hashing::sha256_bytes(&bytes)
    );
    assert_eq!(
        content.chunk_sha256,
        bytes
            .chunks(evidence_access::source_runtime::content::CONTENT_CHUNK_BYTES)
            .map(infrastructure::hashing::sha256_bytes)
            .collect::<Vec<_>>()
    );
    assert_eq!(pool.snapshot().0.readers, 0);
    assert_eq!(pool.snapshot().0.cpu, 0);
    assert_eq!(pool.snapshot().1.readers, 1);
    assert_eq!(pool.snapshot().1.cpu, 1);
    assert!(pool.snapshot().1.bytes <= policy().bytes);
    assert!(pool.snapshot().1.handles <= u64::from(policy().handles));
    drop(content);
    drop(factory);
    drop(routing);
    drop(run);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(global_pool().snapshot().0, baseline);
}

#[test]
fn one_cpu_activity_performs_actual_leaf_read_then_digest_with_no_nested_cpu_reservation() {
    let _gate = GATE.lock().unwrap();
    let (_root, path, bytes) = input();
    let cancel = AtomicBool::new(false);
    let run = RunResources::new(&policy()).unwrap();
    let activity = run.try_activity(&cancel).unwrap();
    assert_eq!(run.pool().snapshot().0.cpu, 0);
    let source = SourceRevisionRef {
        case_id: "run-case".into(),
        source_id: "input".into(),
        revision: 1,
    };
    let expected_sha256 = infrastructure::hashing::sha256_bytes(&bytes);
    let key = LeafReadKey::new(LeafReadIdentity {
        case_id: domain::CaseId("run-case".into()),
        backing: BackingVersionRef::new(
            SourceCaptureRef::new(
                source.clone(),
                AcquisitionId::new("actual-capture").unwrap(),
            )
            .unwrap(),
            path.to_string_lossy().into_owned(),
            Some(expected_sha256.clone()),
            expected_sha256.clone(),
        )
        .unwrap(),
        source_revision: source,
        file_version: None,
        space: AddressSpace::PhysicalByte,
        transform_identity: "identity".into(),
        verification_unit: "run-raw-range".into(),
        version_witness_sha256: expected_sha256.clone(),
        policy_version: "run-resources/1".into(),
    })
    .unwrap();
    let range = ByteRange::new(0, bytes.len() as u64).unwrap();
    let consumer = LeafConsumer {
        target: ConsumerTarget::new(
            GoalId::new("read").unwrap(),
            "actual-reader",
            "actual-range",
        )
        .unwrap(),
        priority: ReadPriority::Normal,
        deadline_unix_ms: None,
    };
    let mut leaf = run
        .acquire_leaf(
            key,
            range,
            consumer,
            HostIoDomainId::unknown(),
            Resources {
                cpu: 1,
                readers: 1,
                handles: 1,
                bytes: bytes.len() as u64,
                ..Default::default()
            },
            &cancel,
        )
        .unwrap();
    assert_eq!(run.pool().snapshot().0.cpu, 1);
    assert_eq!(run.pool().snapshot().0.io_domains, 1);
    let mut file = File::open(&path).unwrap();
    file.seek(SeekFrom::Start(range.start())).unwrap();
    let mut actual = vec![0; bytes.len()];
    file.read_exact(&mut actual).unwrap();
    leaf.record_service_bytes(actual.len() as u64).unwrap();
    drop(file);
    leaf.finish(actual.len() as u64).unwrap();
    assert_eq!(run.pool().snapshot().0.cpu, 0);
    let cpu = run.acquire_cpu(1, &cancel).unwrap();
    assert_eq!(
        infrastructure::hashing::sha256_bytes(&actual),
        expected_sha256
    );
    drop(cpu);
    drop(activity);
    assert_eq!(run.pool().snapshot().0, Resources::default());
}
