use super::*;
use source_kernel::{resource_budget::ResourcePool, source_runtime::resources::WorkspaceAdmission};

fn fixture() -> (tempfile::TempDir, evidence_core::SharedReaderFactory) {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/catalog-admission");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::tempdir_in(workspace).unwrap();
    let archive = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../testdata/fixtures/public-small/lvm-native/mdraid-cross-pv-ext4/md-readback.raw.gz",
    );
    let path = root.path().join("native-ext4.raw");
    std::io::copy(
        &mut flate2::read::GzDecoder::new(std::fs::File::open(archive).unwrap()),
        &mut std::fs::File::create(&path).unwrap(),
    )
    .unwrap();
    let factory =
        evidence_access::source_runtime::open_factory(&path, &domain::DataSourceKind::Raw).unwrap();
    (root, factory)
}

fn filesystem_factory(factory: evidence_core::SharedReaderFactory) -> FilesystemFactory {
    Arc::new(move || {
        Ok(
            Box::new(fs_ext4::Ext4Reader::open(factory.open_reader()?, 0)?)
                as Box<dyn evidence_core::FileSystemReader + Send>,
        )
    })
}

#[test]
fn admitted_native_readers_are_charged_once_and_preserve_actual_ext4_bytes() {
    let (_root, evidence) = fixture();
    let reader_bytes = evidence.reader_memory_bound();
    let per_reader = reader_bytes + 16 * MIB;
    for (memory_readers, worker_limit, expected) in [(3, 3, 3), (4, 2, 2)] {
        let pool = ResourcePool::new(Resources {
            bytes: per_reader * memory_readers,
            readers: memory_readers,
            handles: memory_readers,
            workers: worker_limit,
            ..Default::default()
        });
        let scope = WorkspaceAdmission(pool.clone());
        evidence.bind_reader_scope(Arc::new(WorkspaceAdmission(pool.clone())));
        let admitted = prepare_readers(
            &filesystem_factory(evidence.clone()),
            16,
            reader_bytes,
            0,
            Some(&scope),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(admitted.readers.len(), expected as usize);
        assert_eq!(pool.snapshot().0.bytes, per_reader * expected);
        for reader in &admitted.readers {
            assert!(reader.root().unwrap().is_dir);
            assert!(reader
                .read_file_range("/evidence.bin", 0, 64)
                .unwrap()
                .starts_with(b"cross-pv-evidence-00000000\n"));
        }
        drop(admitted);
        assert_eq!(pool.snapshot().0, Resources::default());
    }
}

#[test]
fn cancellation_releases_catalog_buffers_before_creating_evidence_readers() {
    let (_root, evidence) = fixture();
    let reader_bytes = evidence.reader_memory_bound();
    let pool = ResourcePool::new(Resources {
        bytes: 64 * MIB,
        workers: 4,
        ..Default::default()
    });
    let scope = WorkspaceAdmission(pool.clone());
    evidence.bind_reader_scope(Arc::new(WorkspaceAdmission(pool.clone())));
    assert!(prepare_readers(
        &filesystem_factory(evidence),
        4,
        reader_bytes,
        0,
        Some(&scope),
        &AtomicBool::new(true),
    )
    .is_err());
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn reader_buffer_overflow_keeps_the_requested_bytes_and_representable_limit() {
    let (_root, evidence) = fixture();
    let error = prepare_readers(
        &filesystem_factory(evidence),
        1,
        u64::MAX,
        0,
        None,
        &AtomicBool::new(false),
    )
    .err()
    .expect("the requested reader and catalog buffer cannot fit in u64");
    let persistence_sqlite::DbError::Io(error) = error else {
        panic!("reader buffer overflow must preserve its native I/O cause");
    };
    let Some(ResourceError::Limit {
        resource,
        required,
        limit,
    }) = error
        .get_ref()
        .and_then(|source| source.downcast_ref::<ResourceError>())
    else {
        panic!("reader buffer overflow must preserve the typed resource limit");
    };
    assert_eq!(*resource, domain::structure::ResourceKind::Bytes);
    assert_eq!(*required, u64::MAX);
    assert_eq!(*limit, u64::MAX - 16 * MIB);
}
