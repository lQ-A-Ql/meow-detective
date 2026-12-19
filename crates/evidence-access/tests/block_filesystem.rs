use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use evidence_access::{
    datasource_service::{detect_image_filesystem, ImageFilesystemKind},
    file_service::open_block_filesystem,
};
use evidence_core::RawImageReader;

fn workspace() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/block-filesystem");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[test]
fn typed_iso_constructor_reads_an_embedded_partition_with_native_seek() {
    let directory = workspace();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/iso/medium.iso");
    let image = std::fs::read(source).unwrap();
    let mut disk = vec![0xa5; 4096];
    disk.extend_from_slice(&image);
    disk.extend_from_slice(&[0x5a; 4096]);
    let path = directory.path().join("embedded.raw");
    std::fs::write(&path, &disk).unwrap();
    let filesystem = open_block_filesystem(
        ImageFilesystemKind::Iso9660,
        Box::new(RawImageReader::open(&path).unwrap()),
        4096,
        Some(image.len() as u64),
    )
    .unwrap();
    let mut reader = filesystem
        .open_file_seekable("REPORT/DATA/VALUES.BIN")
        .unwrap();
    reader.seek(SeekFrom::Start(1020)).unwrap();
    let mut bytes = [0u8; 8];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, [252, 253, 254, 255, 0, 1, 2, 3]);
    reader.seek(SeekFrom::End(0)).unwrap();
    assert_eq!(reader.read(&mut bytes).unwrap(), 0);
    assert_eq!(std::fs::read(path).unwrap(), disk);
}

#[test]
fn iso_constructor_cannot_read_beyond_the_published_partition_length() {
    let directory = workspace();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/iso/medium.iso");
    let path = directory.path().join("truncated.raw");
    std::fs::copy(source, &path).unwrap();
    let result = open_block_filesystem(
        ImageFilesystemKind::Iso9660,
        Box::new(RawImageReader::open(&path).unwrap()),
        0,
        Some(16 * 2048),
    );
    assert!(result.is_err());
}

#[test]
fn iso_catalog_charges_index_until_reader_drops_and_releases_on_denial() {
    use source_kernel::resources::{ResourcePool, Resources};
    use std::io::ErrorKind;

    let directory = workspace();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/iso/medium.iso");
    let path = directory.path().join("catalog.iso");
    std::fs::copy(source, &path).unwrap();
    let open = || {
        open_block_filesystem(
            ImageFilesystemKind::Iso9660,
            Box::new(RawImageReader::open(&path).unwrap()),
            0,
            None,
        )
    };

    {
        let pool = ResourcePool::new(Resources {
            bytes: 1024,
            ..Default::default()
        });
        let _scope = pool.enter();
        let Err(evidence_access::file_service::FileServiceError::Io(error)) = open() else {
            panic!("too little working memory must fail before the ISO index is loaded");
        };
        assert_eq!(error.kind(), ErrorKind::OutOfMemory);
        assert_eq!(pool.snapshot().0.bytes, 0);
    }
    {
        let pool = ResourcePool::new(Resources {
            bytes: 512 * 1024,
            ..Default::default()
        });
        let _scope = pool.enter();
        let reader = open().unwrap();
        assert!(pool.snapshot().0.bytes > 0);
        assert!(reader
            .list_children("REPORT")
            .unwrap()
            .iter()
            .any(|node| node.name == "DATA"));
        drop(reader);
        assert_eq!(pool.snapshot().0.bytes, 0);
    }
}

#[test]
fn filesystem_type_label_and_probe_keep_exfat_distinct_from_fat() {
    assert_eq!(
        "EXFAT".parse::<ImageFilesystemKind>().unwrap(),
        ImageFilesystemKind::Exfat
    );
    assert_eq!(
        "FAT32".parse::<ImageFilesystemKind>().unwrap(),
        ImageFilesystemKind::Fat
    );
    assert_eq!(ImageFilesystemKind::Exfat.as_str(), "EXFAT");
    assert!("unsupported".parse::<ImageFilesystemKind>().is_err());
    let directory = workspace();
    let image = testing::builders::minimal_ext4_image();
    let path = directory.path().join("ext4.raw");
    std::fs::write(&path, &image).unwrap();
    let mut reader = RawImageReader::open(&path).unwrap();
    let probe = detect_image_filesystem(&mut reader).unwrap();
    assert_eq!(probe.candidates[0].kind, ImageFilesystemKind::Ext4);
    let filesystem = open_block_filesystem(
        probe.candidates[0].kind,
        Box::new(reader),
        probe.candidates[0].offset,
        probe.candidates[0].length,
    )
    .unwrap();
    assert_eq!(
        filesystem.read_file_range("test.txt", 3, 5).unwrap(),
        b"lo Wo"
    );
}

#[test]
fn ext4_constructor_rejects_a_partition_shorter_than_its_superblock() {
    let directory = workspace();
    let path = directory.path().join("short-ext4.raw");
    let image = testing::builders::minimal_ext4_image();
    std::fs::write(&path, &image).unwrap();
    let result = open_block_filesystem(
        ImageFilesystemKind::Ext4,
        Box::new(RawImageReader::open(&path).unwrap()),
        0,
        Some(1),
    );
    assert!(matches!(
        result,
        Err(evidence_access::file_service::FileServiceError::Io(_))
    ));
    assert_eq!(std::fs::read(path).unwrap(), image);
}

#[test]
fn ext4_constructor_reads_only_the_declared_nonzero_partition_window() {
    let directory = workspace();
    let image = testing::builders::minimal_ext4_image();
    let mut disk = vec![0xa5; 4096];
    disk.extend_from_slice(&image);
    disk.extend_from_slice(&[0x5a; 4096]);
    let path = directory.path().join("embedded-ext4.raw");
    std::fs::write(&path, &disk).unwrap();
    let filesystem = open_block_filesystem(
        ImageFilesystemKind::Ext4,
        Box::new(RawImageReader::open(&path).unwrap()),
        4096,
        Some(image.len() as u64),
    )
    .unwrap();
    assert_eq!(
        filesystem.read_file_range("test.txt", 3, 5).unwrap(),
        b"lo Wo"
    );
    assert_eq!(
        filesystem.read_file_range("test.txt", 0, 64).unwrap(),
        b"Hello World"
    );
    let filesystem = open_block_filesystem(
        ImageFilesystemKind::Ext4,
        Box::new(RawImageReader::open(&path).unwrap()),
        4096,
        Some(4 * 4096),
    )
    .unwrap();
    assert!(filesystem.read_file_range("test.txt", 0, 11).is_err());
    assert_eq!(std::fs::read(path).unwrap(), disk);
}
