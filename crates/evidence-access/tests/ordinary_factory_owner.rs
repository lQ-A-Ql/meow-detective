//! Ordinary RAW/E01 factory ownership; no evidence mutation or private samples.
use std::{io::Read, sync::atomic::AtomicBool};

use domain::DataSourceKind;
use evidence_access::source_runtime::open_factory_in_pool;
use source_kernel::resources::{ResourcePool, Resources, MIB};

fn root_pool() -> ResourcePool {
    ResourcePool::new(Resources {
        bytes: 1536 * MIB,
        metadata: 512 * MIB,
        readers: 4,
        handles: 32,
        cpu: 4,
        workers: 4,
        catalogs: 2,
        io_domains: 4,
    })
}

#[test]
fn raw_metadata_and_cross_thread_reader_keep_one_task_owner_until_last_drop() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("evidence.raw");
    std::fs::write(&path, [0x5a; 8192]).unwrap();
    let root = root_pool();
    let task = root.bounded_scope(root.static_limits(), None).unwrap();
    let pool = task.pool();
    let factory = open_factory_in_pool(
        &path,
        &DataSourceKind::Raw,
        &AtomicBool::new(false),
        None,
        pool.clone(),
    )
    .unwrap();
    let metadata = pool.snapshot().0;
    assert!(metadata.bytes > 0 && metadata.metadata > 0);
    assert_eq!(root.snapshot().0, metadata);
    let factory_copy = factory.clone();
    let mut reader = std::thread::spawn(move || factory_copy.open_reader().unwrap())
        .join()
        .unwrap();
    assert_eq!(pool.snapshot().0.readers, 1);
    assert_eq!(root.snapshot().0, pool.snapshot().0);
    drop(task); // Retires admission, not an already borrowed reader or its metadata.
    assert!(factory.open_reader().is_err());
    drop(factory);
    let mut bytes = [0; 32];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, [0x5a; 32]);
    assert!(root.snapshot().0.metadata > 0);
    drop(reader);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn failed_raw_preparation_returns_every_owner_dimension() {
    let directory = tempfile::tempdir().unwrap();
    let root = root_pool();
    let task = root.bounded_scope(root.static_limits(), None).unwrap();
    assert!(open_factory_in_pool(
        &directory.path().join("missing.raw"),
        &DataSourceKind::Raw,
        &AtomicBool::new(false),
        None,
        task.pool()
    )
    .is_err());
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn e01_plan_and_borrowed_reader_retain_the_original_explicit_owner() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("evidence.E01");
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/segmented");
    for index in 1..=4 {
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                std::fs::File::open(fixtures.join(format!("segmented.E{index:02}.gz"))).unwrap(),
            ),
            &mut std::fs::File::create(image_e01::segment_path(&path, index)).unwrap(),
        )
        .unwrap();
    }
    let root = root_pool();
    let task = root.bounded_scope(root.static_limits(), None).unwrap();
    let factory = open_factory_in_pool(
        &path,
        &DataSourceKind::E01,
        &AtomicBool::new(false),
        None,
        task.pool(),
    )
    .unwrap();
    let mut reader = factory.open_reader().unwrap();
    assert_eq!(root.snapshot().0, task.pool().snapshot().0);
    drop(task);
    assert!(factory.open_reader().is_err());
    drop(factory);
    let mut bytes = [0; 251];
    reader.read_exact(&mut bytes).unwrap();
    assert!(bytes
        .iter()
        .enumerate()
        .all(|(index, byte)| *byte == index as u8));
    assert!(root.snapshot().0.metadata > 0);
    drop(reader);
    assert_eq!(root.snapshot().0, Resources::default());
}
