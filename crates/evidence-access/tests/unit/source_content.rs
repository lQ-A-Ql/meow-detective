use super::*;
use evidence_core::{EvidenceReader, EvidenceReaderFactory, ReaderInfo, SharedReaderFactory};
use std::{
    fs::{File, FileTimes, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    sync::{atomic::AtomicU64, Arc},
};

struct ObservedFactory {
    inner: SharedReaderFactory,
    opened: Arc<AtomicU64>,
}

impl EvidenceReaderFactory for ObservedFactory {
    fn open_reader(&self) -> std::io::Result<Box<dyn EvidenceReader>> {
        self.opened.fetch_add(1, Ordering::Relaxed);
        self.inner.open_reader()
    }
    fn logical_size(&self) -> u64 {
        self.inner.logical_size()
    }
    fn preferred_read_granularity(&self) -> usize {
        self.inner.preferred_read_granularity()
    }
    fn capabilities(&self) -> evidence_core::ReaderCapabilities {
        self.inner.capabilities()
    }
    fn validate_snapshot(&self) -> std::io::Result<()> {
        self.inner.validate_snapshot()
    }
}

struct ObservedReader {
    inner: Box<dyn EvidenceReader>,
    bytes: Arc<AtomicU64>,
}
impl Read for ObservedReader {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(output)?;
        self.bytes.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}
impl Seek for ObservedReader {
    fn seek(&mut self, target: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(target)
    }
}
impl EvidenceReader for ObservedReader {
    fn info(&self) -> &ReaderInfo {
        self.inner.info()
    }
    fn validate_read_scope(&self) -> std::io::Result<()> {
        self.inner.validate_read_scope()
    }
}

#[cfg(windows)]
fn mark_sparse_file(file: &File) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::{Ioctl::FSCTL_SET_SPARSE, IO::DeviceIoControl};

    let mut returned = 0;
    // SAFETY: file owns a live synchronous handle, and returned remains writable for the call.
    let result = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if result == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[test]
fn preparation_captures_large_image_metadata_without_opening_a_content_reader() {
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("large.raw");
    let file = File::create(&path).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_SPARSE_FILE;

        mark_sparse_file(&file).unwrap();
        assert_ne!(
            file.metadata().unwrap().file_attributes() & FILE_ATTRIBUTE_SPARSE_FILE,
            0
        );
    }
    file.set_len(16 * 1024 * 1024 * 1024).unwrap();
    drop(file);
    let opened = Arc::new(AtomicU64::new(0));
    let factory: SharedReaderFactory = Arc::new(ObservedFactory {
        inner: super::super::open_factory(&path, &DataSourceKind::Raw).unwrap(),
        opened: opened.clone(),
    });
    let started = std::time::Instant::now();
    let content = capture_factory(
        &path,
        &DataSourceKind::Raw,
        &factory,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(content.logical_size, 16 * 1024 * 1024 * 1024);
    assert_eq!(opened.load(Ordering::Relaxed), 0);
    let json = serde_json::to_value(&content).unwrap();
    assert!(json.get("logicalSha256").is_none());
    assert!(json.get("chunkSha256").is_none());
    content.validate_snapshot(&AtomicBool::new(false)).unwrap();
    eprintln!(
        "metadata preparation: logical_bytes={} opened_content_readers=0 elapsed_ms={}",
        content.logical_size,
        started.elapsed().as_millis()
    );
}

#[test]
fn preparation_rejects_cancellation_and_accepts_empty_raw_images() {
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("empty.raw");
    File::create(&path).unwrap();
    assert!(matches!(
        capture(&path, &DataSourceKind::Raw, &AtomicBool::new(true)),
        Err(ContentError::Cancelled)
    ));
    let content = capture(&path, &DataSourceKind::Raw, &AtomicBool::new(false)).unwrap();
    assert_eq!(content.logical_size, 0);
    assert!(!content.snapshot.is_empty());
}

#[test]
fn snapshot_reads_only_requested_bytes_and_rejects_changed_source_metadata() {
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("metadata.raw");
    let seed = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/mdraid/oracle.bin"),
    )
    .unwrap();
    let expected = seed.repeat((2 * 1024 * 1024_usize).div_ceil(seed.len()));
    File::create(&path).unwrap().write_all(&expected).unwrap();
    let content = capture(&path, &DataSourceKind::Raw, &AtomicBool::new(false)).unwrap();
    let bytes = Arc::new(AtomicU64::new(0));
    let reader = ObservedReader {
        inner: super::super::open_factory(&path, &DataSourceKind::Raw)
            .unwrap()
            .open_reader()
            .unwrap(),
        bytes: bytes.clone(),
    };
    let content = Arc::new(content);
    let cancel = AtomicBool::new(false);
    let mut reader =
        SnapshotReader::open(content.clone(), &cancel, None, || Ok(Box::new(reader))).unwrap();
    for offset in [0, 1024 * 1024, 0] {
        reader.seek(SeekFrom::Start(offset as u64)).unwrap();
        let mut actual = [0; 4096];
        reader.read_exact(&mut actual).unwrap();
        assert_eq!(actual, expected[offset..offset + actual.len()]);
    }
    assert_eq!(bytes.load(Ordering::Relaxed), 3 * 4096);
    #[cfg(windows)]
    {
        assert_eq!(
            OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap_err()
                .raw_os_error(),
            Some(32)
        );
        drop(reader);
    }
    let changed = OpenOptions::new().write(true).open(&path).unwrap();
    changed
        .set_times(FileTimes::new().set_modified(
            path.metadata().unwrap().modified().unwrap() + std::time::Duration::from_secs(2),
        ))
        .unwrap();
    drop(changed);
    #[cfg(windows)]
    {
        let source = super::super::open_factory(&path, &DataSourceKind::Raw).unwrap();
        assert!(SnapshotFactory::wrap(source, content)
            .try_open_reader_with_cancel(&cancel)
            .is_err());
    }
    #[cfg(not(windows))]
    {
        let mut output = [0x5a; 32];
        assert!(reader.read_exact(&mut output).is_err());
        assert_eq!(output, [0; 32]);
    }
    eprintln!("metadata read audit: requested_bytes=12288 source_bytes=12288");
}

#[cfg(windows)]
#[test]
fn physical_snapshot_factory_holds_the_backing_file_read_only() {
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("lvm-member.raw");
    let expected = [0x5a; 512];
    std::fs::write(&path, expected).unwrap();
    let cancel = AtomicBool::new(false);
    let identity = capture(&path, &DataSourceKind::Raw, &cancel).unwrap();
    let source = super::super::open_factory(&path, &DataSourceKind::Raw).unwrap();
    let factory = SnapshotFactory::wrap(source, Arc::new(identity));
    let mut reader = factory.try_open_reader_with_cancel(&cancel).unwrap();
    assert_eq!(
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap_err()
            .raw_os_error(),
        Some(32)
    );
    reader.validate_read_scope().unwrap();
    reader.seek(SeekFrom::Start(32)).unwrap();
    let mut actual = [0; 128];
    reader.read_exact(&mut actual).unwrap();
    assert_eq!(actual, expected[32..160]);
    drop(reader);
    OpenOptions::new().write(true).open(&path).unwrap();
}

#[cfg(windows)]
#[test]
fn e01_snapshot_preflights_reader_and_window_in_the_explicit_scope() {
    use source_kernel::{
        resources::{ResourcePool, Resources, MIB},
        source_runtime::WorkspaceAdmission,
    };
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/segmented");
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("test.E01");
    for index in 1..=4 {
        let compressed = File::open(fixtures.join(format!("segmented.E{index:02}.gz"))).unwrap();
        std::io::copy(
            &mut flate2::read::GzDecoder::new(compressed),
            &mut File::create(image_e01::segment_path(&path, index)).unwrap(),
        )
        .unwrap();
    }
    let cancel = AtomicBool::new(false);
    let identity = capture(&path, &DataSourceKind::E01, &cancel).unwrap();
    assert_eq!(identity.snapshot.paths().count(), 4);
    let make = || {
        SnapshotFactory::wrap(
            super::super::open_factory(&path, &DataSourceKind::E01).unwrap(),
            Arc::new(identity.clone()),
        )
    };
    let limits = |handles| Resources {
        bytes: 64 * MIB,
        metadata: 64 * MIB,
        readers: 1,
        handles,
        ..Default::default()
    };
    let tight = ResourcePool::new(limits(7));
    let factory = make();
    factory.bind_reader_scope(Arc::new(WorkspaceAdmission(tight.clone())));
    let error = factory.try_open_reader_with_cancel(&cancel).err().unwrap();
    assert!(matches!(
        error
            .get_ref()
            .and_then(|cause| cause.downcast_ref::<source_kernel::resources::ResourceError>()),
        Some(source_kernel::resources::ResourceError::Limit {
            resource: domain::structure::ResourceKind::Handles,
            required: 8,
            limit: 7,
        })
    ));
    assert_eq!(tight.snapshot().0, Resources::default());
    let pool = ResourcePool::new(limits(8));
    let factory = make();
    factory.bind_reader_scope(Arc::new(WorkspaceAdmission(pool.clone())));
    let mut reader = factory.try_open_reader_with_cancel(&cancel).unwrap();
    let held = pool.snapshot().0;
    assert_eq!((held.readers, held.handles), (1, 8));
    let mut actual = Vec::new();
    reader.read_to_end(&mut actual).unwrap();
    let expected = (0..3 * 1024 * 1024)
        .map(|i| (i % 251) as u8)
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);
    drop(reader);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn e01_preparation_records_logical_length_and_segment_snapshot() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let content = capture(&path, &DataSourceKind::E01, &AtomicBool::new(false)).unwrap();
    let reader = image_e01::E01Reader::open(&path).unwrap();
    assert_eq!(content.logical_size, reader.info().size);
    assert_eq!(content.snapshot.paths().count(), 1);
    content.validate_snapshot(&AtomicBool::new(false)).unwrap();
}
