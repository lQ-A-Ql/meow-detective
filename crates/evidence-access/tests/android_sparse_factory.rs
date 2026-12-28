#![cfg(feature = "android")]

use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::DataSourceKind;
use evidence_core::SharedReaderFactory;
use source_kernel::resources::global_pool;
use source_kernel::resources::Resources;
use source_kernel::resources::MIB;
use source_kernel::source_runtime::WorkspaceAdmission;

fn sparse_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(image_android::SPARSE_MAGIC.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(0u16.to_le_bytes());
    bytes.extend(28u16.to_le_bytes());
    bytes.extend(12u16.to_le_bytes());
    bytes.extend(4u32.to_le_bytes());
    bytes.extend(4u32.to_le_bytes());
    bytes.extend(3u32.to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    for (kind, blocks, payload) in [
        (image_android::SPARSE_RAW_CHUNK, 1u32, b"ABCD".as_slice()),
        (image_android::SPARSE_FILL_CHUNK, 2u32, b"1234".as_slice()),
        (image_android::SPARSE_DONT_CARE_CHUNK, 1u32, b"".as_slice()),
    ] {
        bytes.extend(kind.to_le_bytes());
        bytes.extend(0u16.to_le_bytes());
        bytes.extend(blocks.to_le_bytes());
        bytes.extend((12u32 + payload.len() as u32).to_le_bytes());
        bytes.extend(payload);
    }
    bytes
}

fn fixture() -> (tempfile::TempDir, std::path::PathBuf, SharedReaderFactory) {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/sparse-factory");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::tempdir_in(workspace).unwrap();
    let path = root.path().join("evidence.sparse");
    std::fs::write(&path, sparse_bytes()).unwrap();
    let factory =
        evidence_access::source_runtime::open_factory(&path, &DataSourceKind::AndroidSparse)
            .unwrap();
    (root, path, factory)
}

fn limits() -> Resources {
    Resources {
        bytes: 32 * MIB,
        metadata: 32 * MIB,
        readers: 2,
        handles: 2,
        workers: 1,
        cpu: 1,
        ..Default::default()
    }
}

#[test]
fn sparse_factory_keeps_independent_positions_and_reader_permits() {
    let (_root, _path, factory) = fixture();
    assert_eq!(factory.logical_size(), 16);
    assert!(factory.capabilities().independent_cursor);
    let workspace = global_pool().bounded_scope(limits(), None).unwrap();
    let pool = workspace.pool();
    factory.bind_reader_scope(Arc::new(WorkspaceAdmission(pool.clone())));
    let mut first = factory.open_reader().unwrap();
    let mut second = factory.open_reader().unwrap();
    assert_eq!(pool.snapshot().0.readers, 2);
    assert_eq!(pool.snapshot().0.handles, 2);
    let mut bytes = [0u8; 4];
    first.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"ABCD");
    second.seek(SeekFrom::Start(6)).unwrap();
    second.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"3412");
    first.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"1234");
    drop(factory);
    assert_eq!(pool.snapshot().0.readers, 2);
    second.seek(SeekFrom::Start(12)).unwrap();
    second.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, [0; 4]);
    drop(first);
    assert_eq!(pool.snapshot().0.readers, 1);
    drop(second);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn sparse_factory_rejects_source_replacement_and_cancelled_open() {
    let (_root, path, factory) = fixture();
    let cancel = AtomicBool::new(true);
    assert_eq!(
        factory
            .try_open_reader_with_cancel(&cancel)
            .err()
            .unwrap()
            .kind(),
        std::io::ErrorKind::Interrupted
    );
    std::fs::rename(&path, path.with_extension("original")).unwrap();
    std::fs::write(&path, sparse_bytes()).unwrap();
    assert!(factory.validate_snapshot().is_err());
    assert!(factory.open_reader().is_err());
}

#[test]
fn sparse_factory_refuses_unadmitted_readers_without_retaining_resources() {
    let (_root, _path, factory) = fixture();
    let workspace = global_pool()
        .bounded_scope(
            Resources {
                readers: 0,
                ..limits()
            },
            None,
        )
        .unwrap();
    let pool = workspace.pool();
    factory.bind_reader_scope(Arc::new(WorkspaceAdmission(pool.clone())));
    assert!(factory.open_reader().is_err());
    assert_eq!(pool.snapshot().0, Resources::default());
}
