use evidence_access::source_runtime::open_factory;
use source_kernel::resources::clear_e01_reader_cache_for_case;
use source_kernel::resources::global_pool;
use source_kernel::resources::open_e01_reader_cached;
use std::{
    io::{Read, Seek, SeekFrom},
    sync::Mutex,
};
static SERIAL: Mutex<()> = Mutex::new(());

#[test]
fn raw_readers_own_permits_after_the_factory_has_dropped() {
    let _lock = SERIAL.lock().unwrap();
    let before = global_pool().snapshot().0;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("source.raw");
    std::fs::write(&path, [3; 8192]).unwrap();
    let factory = open_factory(&path, &domain::DataSourceKind::Raw).unwrap();
    let mut a = factory.open_reader().unwrap();
    let b = factory.open_reader().unwrap();
    drop(factory);
    assert_eq!(global_pool().snapshot().0.readers, before.readers + 2);
    let mut bytes = [0; 10];
    a.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, [3; 10]);
    drop(a);
    assert_eq!(global_pool().snapshot().0.readers, before.readers + 1);
    drop(b);
    assert_eq!(global_pool().snapshot().0, before);
}
#[test]
fn e01_metadata_is_charged_once_and_survives_eviction_until_the_last_reader_drops() {
    let _lock = SERIAL.lock().unwrap();
    let before = global_pool().snapshot().0;
    let path = testing::fixtures::tiny_e01_image();
    let case = "resource-sharing";
    let mut a = open_e01_reader_cached(&path, case).unwrap();
    let first = global_pool().snapshot().0;
    let mut b = open_e01_reader_cached(&path, case).unwrap();
    let second = global_pool().snapshot().0;
    assert_eq!(first.metadata, second.metadata);
    assert_eq!(second.readers, before.readers + 2);
    clear_e01_reader_cache_for_case(case);
    assert_eq!(global_pool().snapshot().0.metadata, first.metadata);
    let mut x = [0; 8];
    let mut y = [0; 8];
    a.seek(SeekFrom::Start(0)).unwrap();
    b.seek(SeekFrom::Start(4)).unwrap();
    a.read_exact(&mut x).unwrap();
    b.read_exact(&mut y).unwrap();
    assert_ne!(x, y);
    drop(a);
    assert_eq!(global_pool().snapshot().0.metadata, first.metadata);
    drop(b);
    assert_eq!(global_pool().snapshot().0, before);
}
#[test]
fn failed_open_releases_the_reader_and_handle_reservation() {
    let _lock = SERIAL.lock().unwrap();
    let before = global_pool().snapshot().0;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("source.raw");
    std::fs::write(&path, [0; 512]).unwrap();
    let factory = open_factory(&path, &domain::DataSourceKind::Raw).unwrap();
    let planned = global_pool().snapshot().0;
    std::fs::remove_file(path).unwrap();
    assert!(factory.open_reader().is_err());
    assert_eq!(global_pool().snapshot().0, planned);
    drop(factory);
    assert_eq!(global_pool().snapshot().0, before);
}

#[test]
fn reader_open_returns_busy_when_bound_memory_is_occupied() {
    use source_kernel::resources::ResourcePool;
    use source_kernel::resources::Resources;
    let _lock = SERIAL.lock().unwrap();
    let before = global_pool().snapshot().0;
    let path = testing::fixtures::tiny_e01_image();
    let factory = open_factory(&path, &domain::DataSourceKind::E01).unwrap();
    let pool = ResourcePool::new(Resources {
        bytes: factory.reader_memory_bound(),
        readers: 1,
        handles: 1,
        ..Default::default()
    });
    factory.bind_reader_scope(std::sync::Arc::new(
        source_kernel::source_runtime::WorkspaceAdmission(pool.clone()),
    ));
    let occupied = pool
        .try_acquire(
            Resources {
                bytes: pool.limits().bytes,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let result = factory.open_reader();
    assert_eq!(result.err().unwrap().kind(), std::io::ErrorKind::WouldBlock);
    drop(occupied);
    let mut reader = factory.open_reader().unwrap();
    assert_eq!(pool.snapshot().0.bytes, factory.reader_memory_bound());
    assert_eq!(pool.snapshot().0.readers, 1);
    assert_eq!(pool.snapshot().0.handles, 1);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes.len(), 8 * 512);
    assert_eq!(&bytes[..12], b"FWB-TINY-E01");
    drop(factory);
    assert_eq!(pool.snapshot().0.readers, 1);
    assert_eq!(pool.snapshot().0.handles, 1);
    drop(reader);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(global_pool().snapshot().0, before);
}
