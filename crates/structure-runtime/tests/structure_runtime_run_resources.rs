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
use source_kernel::resources::global_pool;
use source_kernel::resources::ResourceError;
use source_kernel::resources::Resources;
use source_kernel::resources::GLOBAL_BYTES;
use source_kernel::resources::MIB;
use source_kernel::source_runtime::ConsumerTarget;
use source_kernel::source_runtime::GoalId;
use source_kernel::source_runtime::LeafConsumer;
use source_kernel::source_runtime::LeafReadIdentity;
use source_kernel::source_runtime::LeafReadKey;
use structure_runtime::structure_runtime::RunResources;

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

#[test]
fn native_catalog_first_reader_is_reserved_before_dispatch_without_double_charging() {
    let _gate = GATE.lock().unwrap();
    let cancel = AtomicBool::new(false);
    let run = RunResources::new(&policy()).unwrap();
    let mut registry = structure_runtime::structure_runtime::registered_registry().unwrap();
    structure_runtime::structure_runtime::register_native_discovery(&mut registry).unwrap();
    structure_runtime::structure_runtime::register_native_catalog(
        &mut registry,
        Vec::new(),
        None,
        None,
    )
    .unwrap();
    let materialization_floor = registry
        .get("native-materialize", "materialize-native-plan")
        .unwrap()
        .dispatch_floor();
    let floor = registry
        .get("native-catalog", "build-source-catalog")
        .unwrap()
        .dispatch_floor();
    let reader_floor = evidence_access::datasource_service::catalog_reader_floor();
    assert_eq!(materialization_floor, reader_floor);
    assert_eq!(
        floor,
        Resources {
            catalogs: 1,
            ..reader_floor
        }
    );
    let inventory_floor = registry
        .get("native-catalog", "build-bluestore-catalog")
        .unwrap()
        .dispatch_floor();
    assert_eq!(
        inventory_floor,
        Resources {
            catalogs: 1,
            ..Default::default()
        }
    );

    let occupied = run
        .pool()
        .try_acquire(
            Resources {
                workers: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert!(matches!(
        run.try_activity_with_floor(floor, &cancel),
        Err(ResourceError::Busy)
    ));
    drop(occupied);

    let activity = run.try_activity_with_floor(floor, &cancel).unwrap();
    assert_eq!(run.pool().snapshot().0.workers, 1);
    let scope = activity.pool().enter();
    let reader = source_kernel::resources::current_pool()
        .try_acquire(floor, None)
        .unwrap();
    assert_eq!(run.pool().snapshot().0.workers, 1);
    assert_eq!(
        run.pool().snapshot().0.bytes,
        floor.bytes + policy().page_bytes
    );
    assert!(matches!(
        source_kernel::resources::current_pool().try_acquire(floor, None),
        Err(ResourceError::Limit { .. } | ResourceError::Busy)
    ));
    activity.pool().reduce_reservation_floor(Resources {
        bytes: policy().page_bytes,
        ..Default::default()
    });
    assert_eq!(
        run.pool().snapshot().0.workers,
        1,
        "live reader remains charged"
    );
    drop(reader);
    assert_eq!(
        run.pool().snapshot().0,
        Resources {
            bytes: policy().page_bytes,
            ..Default::default()
        }
    );
    drop(scope);
    drop(activity);
    assert_eq!(run.pool().snapshot().0, Resources::default());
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
    let template_handles = pool.snapshot().0.handles;
    assert_eq!(template_handles, 0);
    let mut reader = factory.open_reader().unwrap();
    assert_eq!(pool.snapshot().0.readers, 1);
    assert_eq!(pool.snapshot().0.handles, template_handles + 1);
    assert_eq!(
        global_pool().snapshot().0.handles,
        baseline.handles + template_handles + 1
    );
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
    let mut preview = image_access::e01_reader_cache::open_e01_reader_cached(&path, &case).unwrap();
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
    image_access::e01_reader_cache::clear_e01_reader_cache_for_case(&case);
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
    let mut preview = image_access::e01_reader_cache::open_e01_reader_cached(&path, &case).unwrap();
    assert_eq!(preview_pool.snapshot().0.readers, 1);
    assert_eq!(preview_pool.snapshot().0.handles, 1);
    assert_eq!(preview_pool.snapshot().0.metadata, 0);
    assert_eq!(pool.snapshot().0, imported_charge);
    assert!(matches!(
        image_access::e01_reader_cache::open_e01_reader_cached(&path, &case),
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
    image_access::e01_reader_cache::clear_e01_reader_cache_for_case(&case);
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
    policy.bytes = 4096;
    policy.page_bytes = 1024;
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
    let required = match error.get_ref().unwrap().downcast_ref::<ResourceError>() {
        Some(ResourceError::Limit {
            resource: ResourceKind::Bytes,
            required,
            limit,
        }) if *required > *limit && *limit == policy.bytes => *required,
        other => panic!("expected typed RAW memory denial, got {other:?}"),
    };
    let failure = structure_runtime::structure_runtime::classify_input_error(&error).unwrap();
    assert_eq!(
        failure,
        TargetFailure::ResourceLimit {
            resource: ResourceKind::Bytes,
            required,
            limit: policy.bytes,
        }
    );
    failure.validate().unwrap();
    let wrapped = std::io::Error::other(source_kernel::source_runtime::LeafCacheError::Io(
        Arc::new(error),
    ));
    assert_eq!(
        structure_runtime::structure_runtime::classify_input_error(&wrapped),
        Some(failure)
    );
    assert_eq!(run.pool().snapshot().0, Resources::default());
}

#[test]
fn activity_floor_is_reused_by_actual_raw_and_e01_parser_admission() {
    let _gate = GATE.lock().unwrap();
    let (_raw_root, raw_path, expected) = input();
    let (_e01_root, e01_path, _) = e01_input();
    let cancel = Arc::new(AtomicBool::new(false));
    for (path, kind, parser_bytes) in [
        (raw_path, domain::DataSourceKind::Raw, 8 * MIB),
        (e01_path, domain::DataSourceKind::E01, 1024 * MIB),
    ] {
        let mut policy = policy();
        policy.bytes = parser_bytes;
        let run = RunResources::new(&policy).unwrap();
        let activity = run.try_activity(&cancel).unwrap();
        let pool = activity.pool();
        assert_eq!(run.pool().snapshot().0.bytes, policy.page_bytes);
        assert_eq!(pool.snapshot().0.cpu, 0);
        let routing = pool.enter();
        let factory =
            evidence_access::source_runtime::open_factory_with_cancel(&path, &kind, &cancel)
                .unwrap();
        let mut reader = factory.open_reader_with_cancel(&cancel).unwrap();
        let mut actual = Vec::new();
        reader.read_to_end(&mut actual).unwrap();
        match kind {
            domain::DataSourceKind::Raw => assert_eq!(actual, expected),
            domain::DataSourceKind::E01 => {
                assert_eq!(actual.len(), 8 * 512);
                assert_eq!(&actual[..12], b"FWB-TINY-E01");
            }
            _ => unreachable!(),
        }
        drop(reader);
        drop(factory);
        assert_eq!(pool.snapshot().0, Resources::default());
        assert_eq!(run.pool().snapshot().0.bytes, policy.page_bytes);
        drop(routing);
        drop(activity);
        assert_eq!(run.pool().snapshot().0, Resources::default());
    }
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
        version_witness_blake3: blake3::hash(&bytes).to_string(),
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
    let mut leaf = acquire_leaf(
        &run,
        key,
        range,
        consumer,
        source_kernel::source_runtime::identify_host_io_domain([&File::open(&path).unwrap()])
            .unwrap(),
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
    let cpu = run
        .pool()
        .acquire_blocking(
            Resources {
                cpu: 1,
                ..Default::default()
            },
            &cancel,
        )
        .unwrap();
    assert_eq!(
        infrastructure::hashing::sha256_bytes(&actual),
        expected_sha256
    );
    drop(cpu);
    drop(activity);
    assert_eq!(run.pool().snapshot().0, Resources::default());
}

#[test]
fn actual_raw_handle_limit_waits_and_resumes_after_the_last_borrowed_reader_releases() {
    let _gate = GATE.lock().unwrap();
    let (_root, path, expected) = input();
    let mut policy = policy();
    policy.readers = 2;
    policy.handles = 32;
    let cancel = Arc::new(AtomicBool::new(false));
    let run = RunResources::new(&policy).unwrap();
    let pool = run.pool();
    let factory = factory(&run, &path, &cancel);
    let first = factory.open_reader().unwrap();
    let remaining_handles = u64::from(policy.handles) - pool.snapshot().0.handles;
    let handles = pool
        .try_acquire(
            Resources {
                handles: remaining_handles,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let files = (0..remaining_handles)
        .map(|_| File::open(&path).unwrap())
        .collect::<Vec<_>>();
    let (started, waiting) = std::sync::mpsc::sync_channel(0);
    let (finished, completed) = std::sync::mpsc::sync_channel(0);
    std::thread::scope(|scope| {
        let factory = factory.clone();
        let token = cancel.clone();
        let expected = &expected;
        scope.spawn(move || {
            assert!(matches!(
                factory.open_reader(),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
            ));
            started.send(()).unwrap();
            let mut reader = factory.open_reader_with_cancel(&token).unwrap();
            let mut actual = Vec::new();
            reader.read_to_end(&mut actual).unwrap();
            assert_eq!(&actual, expected);
            finished.send(()).unwrap();
        });
        waiting
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(completed.try_recv().is_err());
        assert_eq!(pool.snapshot().0.handles, 32);
        assert_eq!(pool.snapshot().0.readers, 1);
        drop(first);
        completed
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
    });
    assert_eq!(pool.snapshot().1.handles, 32);
    drop(files);
    drop(handles);
    drop(factory);
    drop(run);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert!(!cancel.load(Ordering::Acquire));
}

#[test]
fn a_waiting_actual_raw_reader_expires_without_changing_cancel_or_retaining_resources() {
    let _gate = GATE.lock().unwrap();
    let (_root, path, _) = input();
    let mut policy = policy();
    policy.deadline_unix_ms = Some(chrono::Utc::now().timestamp_millis() as u64 + 750);
    let cancel = Arc::new(AtomicBool::new(false));
    let run = RunResources::new(&policy).unwrap();
    let pool = run.pool();
    let factory = factory(&run, &path, &cancel);
    let first = factory.open_reader().unwrap();
    let error = factory.open_reader_with_cancel(&cancel).err().unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    assert_eq!(
        structure_runtime::structure_runtime::classify_input_error(&error),
        Some(TargetFailure::DeadlineExceeded)
    );
    assert_eq!(pool.snapshot().0.readers, 1);
    assert_eq!(pool.snapshot().1.readers, 1);
    assert!(!cancel.load(Ordering::Acquire));
    drop(first);
    drop(factory);
    drop(run);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn an_activity_larger_than_the_process_limit_fails_without_waiting() {
    let _gate = GATE.lock().unwrap();
    let process_limit = source_kernel::resources::process_resource_policy().root_bytes;
    let mut policy = policy();
    policy.bytes = process_limit + 1;
    policy.page_bytes = policy.bytes;
    let run = RunResources::new(&policy).unwrap();
    let error = run.try_activity(&AtomicBool::new(false)).err().unwrap();
    assert!(matches!(
        error,
        ResourceError::Limit {
            resource: ResourceKind::Bytes,
            required,
            limit,
        } if required == policy.page_bytes && limit == process_limit
    ));
    assert_eq!(run.pool().snapshot().0, Resources::default());
}

#[test]
fn actual_leaf_readers_wait_for_the_run_io_domain_budget_and_release_it() {
    use source_kernel::source_runtime::global_leaf_admission;
    use source_kernel::source_runtime::identify_host_io_domain as identify;
    use std::time::{Duration, Instant};

    let _gate = GATE.lock().unwrap();
    let (_first_root, first_path, expected) = input();
    let (_second_root, second_path, _) = input();
    let first_file = File::open(&first_path).unwrap();
    let second_file = File::open(&second_path).unwrap();
    let domain = identify([&first_file]).unwrap();
    assert!(domain.as_known().is_some());
    assert_eq!(domain, identify([&second_file]).unwrap());
    let mut policy = policy();
    policy.cpu = 2;
    policy.readers = 2;
    policy.io_domains = domain.device_keys().len() as u32;
    let run = RunResources::new(&policy).unwrap();
    let cancel = AtomicBool::new(false);
    let range = ByteRange::new(0, expected.len() as u64).unwrap();
    let request = Resources {
        bytes: range.length(),
        readers: 1,
        handles: 1,
        cpu: 1,
        ..Default::default()
    };
    let consumer = |id: &str| LeafConsumer {
        target: ConsumerTarget::new(GoalId::new("actual-domain-read").unwrap(), id, id).unwrap(),
        priority: ReadPriority::Normal,
        deadline_unix_ms: None,
    };
    let key = |path: &std::path::Path| {
        let source = SourceRevisionRef {
            case_id: "domain-budget".into(),
            source_id: path.to_string_lossy().into_owned(),
            revision: 1,
        };
        let digest = blake3::hash(&expected).to_string();
        LeafReadKey::new(LeafReadIdentity {
            case_id: domain::CaseId(source.case_id.clone()),
            backing: BackingVersionRef::new(
                SourceCaptureRef::new(source.clone(), AcquisitionId::new("actual-raw").unwrap())
                    .unwrap(),
                path.to_string_lossy().into_owned(),
                Some(digest.clone()),
                digest.clone(),
            )
            .unwrap(),
            source_revision: source,
            file_version: None,
            space: AddressSpace::PhysicalByte,
            transform_identity: "identity".into(),
            verification_unit: "io-domain-budget".into(),
            version_witness_blake3: digest,
            policy_version: "run-resources/1".into(),
        })
        .unwrap()
    };
    let mut first = acquire_leaf(
        &run,
        key(&first_path),
        range,
        consumer("first"),
        domain.clone(),
        request,
        &cancel,
    )
    .unwrap();
    let before = global_leaf_admission().snapshot().resource_busy_requeues;
    std::thread::scope(|threads| {
        let (finished, completed) = std::sync::mpsc::sync_channel(1);
        let second_key = key(&second_path);
        let expected = &expected;
        let run = &run;
        let cancel = &cancel;
        threads.spawn(move || {
            let mut permit = acquire_leaf(
                run,
                second_key,
                range,
                consumer("second"),
                domain,
                request,
                cancel,
            )
            .unwrap();
            let mut file = second_file;
            let mut bytes = vec![0; expected.len()];
            file.read_exact(&mut bytes).unwrap();
            assert_eq!(&bytes, expected);
            permit.record_service_bytes(bytes.len() as u64).unwrap();
            permit.finish(bytes.len() as u64).unwrap();
            finished.send(()).unwrap();
        });
        let waiting = Instant::now();
        while global_leaf_admission().snapshot().resource_busy_requeues == before {
            assert!(waiting.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert!(completed.try_recv().is_err());
        assert_eq!(
            run.pool().snapshot().0.io_domains,
            u64::from(policy.io_domains)
        );
        let mut file = first_file;
        let mut bytes = vec![0; expected.len()];
        file.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, expected);
        first.record_service_bytes(bytes.len() as u64).unwrap();
        first.finish(bytes.len() as u64).unwrap();
        completed.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    assert_eq!(
        run.pool().snapshot().1.io_domains,
        u64::from(policy.io_domains)
    );
    assert_eq!(run.pool().snapshot().0, Resources::default());
}

fn acquire_leaf<'cancel>(
    run: &RunResources,
    key: LeafReadKey,
    range: ByteRange,
    consumer: LeafConsumer,
    domain: source_kernel::source_runtime::HostIoDomainId,
    resources: Resources,
    cancel: &'cancel AtomicBool,
) -> Result<
    source_kernel::source_runtime::LeafIoPermit<'cancel>,
    source_kernel::source_runtime::LeafAdmissionError,
> {
    let _scope = run.enter();
    source_kernel::source_runtime::global_leaf_admission().acquire(
        key,
        range,
        consumer,
        domain,
        cancel,
        None,
        resources,
        || Ok(()),
    )
}
