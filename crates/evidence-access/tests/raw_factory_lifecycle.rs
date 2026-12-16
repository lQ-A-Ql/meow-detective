use std::{
    io::{Read, Seek, SeekFrom},
    sync::Arc,
};

use domain::DataSourceKind;
use evidence_access::source_runtime::open_factory;
use source_kernel::resources::global_pool;
use source_kernel::resources::Resources;
use source_kernel::resources::MIB;
use source_kernel::source_runtime::WorkspaceAdmission;

#[test]
fn raw_factory_keeps_independent_handles_and_releases_every_reader_permit() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("evidence.raw");
    let expected = (0..8192)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    std::fs::write(&path, &expected).unwrap();
    let initial = global_pool().snapshot().0;
    let factory = open_factory(&path, &DataSourceKind::Raw).unwrap();
    assert_eq!(global_pool().snapshot().0.handles, initial.handles);
    let workspace = global_pool()
        .bounded_scope(
            Resources {
                bytes: 8 * MIB,
                metadata: MIB,
                readers: 2,
                handles: 2,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let pool = workspace.pool();
    factory.bind_reader_scope(Arc::new(WorkspaceAdmission(pool.clone())));
    let mut first = factory.open_reader().unwrap();
    let mut second = factory.open_reader().unwrap();
    assert_eq!(pool.snapshot().0.readers, 2);
    assert_eq!(pool.snapshot().0.handles, 2);
    assert!(factory.open_reader().is_err());
    drop(factory);
    first.seek(SeekFrom::Start(123)).unwrap();
    second.seek(SeekFrom::Start(4000)).unwrap();
    let mut bytes = [0; 64];
    first.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes.as_slice(), &expected[123..187]);
    second.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes.as_slice(), &expected[4000..4064]);
    drop(first);
    assert_eq!(pool.snapshot().0.readers, 1);
    drop(second);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn mapped_factory_preserves_admitted_metadata_and_rejects_replaced_members() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("disk.vmdk");
    let extent = root.path().join("extent.raw");
    std::fs::write(&extent, vec![0x5a; 8192]).unwrap();
    std::fs::write(&path,
        "# Disk DescriptorFile\nparentCID=ffffffff\ncreateType=\"monolithicFlat\"\nRW 16 FLAT \"extent.raw\" 0\n",
    ).unwrap();
    let factory = open_factory(&path, &DataSourceKind::Raw).unwrap();
    assert_eq!(factory.logical_size(), 8192);
    let mut reader = factory.open_reader().unwrap();
    assert_eq!(reader.info().kind, "vmdk");
    let mut bytes = [0; 32];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, [0x5a; 32]);
    std::fs::rename(&extent, root.path().join("original.raw")).unwrap();
    std::fs::write(&extent, vec![0x6b; 8192]).unwrap();
    assert!(factory.validate_snapshot().is_err());
    assert!(factory.open_reader().is_err());
}

#[test]
fn raw_factory_readers_preserve_exact_bytes_during_concurrent_seeks_and_reads() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("parallel.raw");
    let expected = (0..65536)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    std::fs::write(&path, &expected).unwrap();
    let factory = open_factory(&path, &DataSourceKind::Raw).unwrap();
    let readers = [
        factory.open_reader().unwrap(),
        factory.open_reader().unwrap(),
    ];
    let barrier = std::sync::Barrier::new(readers.len());
    std::thread::scope(|scope| {
        for (ordinal, mut reader) in readers.into_iter().enumerate() {
            let expected = &expected;
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                let mut bytes = [0; 257];
                for index in 0..128 {
                    let offset = (ordinal * 32768 + index * 127) % (expected.len() - bytes.len());
                    reader.seek(SeekFrom::Start(offset as u64)).unwrap();
                    reader.read_exact(&mut bytes).unwrap();
                    assert_eq!(bytes.as_slice(), &expected[offset..offset + bytes.len()]);
                }
            });
        }
    });
}
