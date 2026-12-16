use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use evidence_access::{
    datasource_service::ImageFilesystemKind,
    file_service::{open_block_filesystem, open_filesystem_range_file},
};
use evidence_core::{
    FileRangeMode, FileSeekMode, FileSystemReadCapabilities, FileSystemReader, Iso9660Reader,
    LogicalFsReader, RawImageReader,
};
use testing::builders::minimal_erofs_image;
use testing::builders::minimal_ext4_image;
use testing::builders::minimal_f2fs_image;

fn workspace() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/filesystem-capabilities/filesystems");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[test]
fn real_filesystems_declare_and_deliver_bounded_ranges_and_native_cursors() {
    let directory = workspace();
    for (kind, image, entry, expected, seek_mode) in [
        (
            ImageFilesystemKind::Ext4,
            minimal_ext4_image(),
            "test.txt",
            b"Hello World".as_slice(),
            FileSeekMode::Unavailable,
        ),
        (
            ImageFilesystemKind::F2fs,
            minimal_f2fs_image(),
            "hello.txt",
            b"Hello F2FS".as_slice(),
            FileSeekMode::Native,
        ),
        (
            ImageFilesystemKind::Erofs,
            minimal_erofs_image(),
            "hello.txt",
            b"Hello EROFS!".as_slice(),
            FileSeekMode::Native,
        ),
    ] {
        let path = directory.path().join(format!("{kind:?}.raw"));
        std::fs::write(&path, &image).unwrap();
        let filesystem = open_block_filesystem(
            kind,
            Box::new(RawImageReader::open(&path).unwrap()),
            0,
            Some(image.len() as u64),
        )
        .unwrap();
        assert_eq!(
            filesystem.read_capabilities(),
            FileSystemReadCapabilities {
                range: FileRangeMode::BoundedRandom,
                seek: seek_mode,
            }
        );
        assert_eq!(
            filesystem.read_file_range(entry, 2, 5).unwrap(),
            expected[2..7]
        );
        assert!(filesystem.read_file_range(entry, 0, 0).unwrap().is_empty());
        assert!(filesystem
            .read_file_range(entry, u64::MAX, 16)
            .unwrap()
            .is_empty());
        if seek_mode == FileSeekMode::Native {
            assert_independent_native_cursors(filesystem.as_ref(), entry, expected);
        } else {
            assert_eq!(
                filesystem.open_file_seekable(entry).err().unwrap().kind(),
                std::io::ErrorKind::Unsupported
            );
        }
        let mut file =
            open_filesystem_range_file(filesystem, entry.into(), expected.len() as u64).unwrap();
        file.seek(SeekFrom::End(-3)).unwrap();
        let mut suffix = Vec::new();
        file.read_to_end(&mut suffix).unwrap();
        assert_eq!(suffix, expected[expected.len() - 3..]);
        assert_eq!(file.read(&mut [0xff; 8]).unwrap(), 0);
        file.seek(SeekFrom::Start(0)).unwrap();
        let mut prefix = [0u8; 5];
        file.read_exact(&mut prefix).unwrap();
        assert_eq!(prefix, expected[..5]);
        assert_eq!(std::fs::read(path).unwrap(), image);
    }
}

fn assert_independent_native_cursors(
    filesystem: &dyn FileSystemReader,
    entry: &str,
    expected: &[u8],
) {
    let mut first = filesystem.open_file_seekable(entry).unwrap();
    let mut second = filesystem.open_file_seekable(entry).unwrap();
    second.seek(SeekFrom::Start(4)).unwrap();
    let mut prefix = [0u8; 3];
    first.read_exact(&mut prefix).unwrap();
    let mut middle = [0u8; 3];
    second.read_exact(&mut middle).unwrap();
    assert_eq!(prefix, expected[..3]);
    assert_eq!(middle, expected[4..7]);
    first.read_exact(&mut prefix).unwrap();
    assert_eq!(prefix, expected[3..6]);
}

#[test]
fn ext4_range_cursor_preserves_sparse_tail_and_declared_eof() {
    let directory = workspace();
    let mut image = minimal_ext4_image();
    let inode = 2 * 4096 + 2 * 256;
    let file_size = 5 * 4096 + 13;
    image[inode + 4..inode + 8].copy_from_slice(&(file_size as u32).to_le_bytes());
    let path = directory.path().join("sparse.raw");
    std::fs::write(&path, &image).unwrap();
    let filesystem = open_block_filesystem(
        ImageFilesystemKind::Ext4,
        Box::new(RawImageReader::open(&path).unwrap()),
        0,
        Some(image.len() as u64),
    )
    .unwrap();
    assert_eq!(
        filesystem.read_file_range("test.txt", 4096, 37).unwrap(),
        [0; 37]
    );
    let mut file =
        open_filesystem_range_file(filesystem, "test.txt".into(), file_size as u64).unwrap();
    file.seek(SeekFrom::End(-17)).unwrap();
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, [0; 17]);
    assert_eq!(file.read(&mut [0xff; 1]).unwrap(), 0);
    file.seek(SeekFrom::Start(0)).unwrap();
    let mut prefix = [0u8; 11];
    file.read_exact(&mut prefix).unwrap();
    assert_eq!(&prefix, b"Hello World");
    assert_eq!(std::fs::read(path).unwrap(), image);
}

#[test]
fn logical_files_declare_only_the_exposed_sequential_operation() {
    let directory = workspace();
    let path = directory.path().join("evidence.txt");
    let expected = b"actual logical evidence";
    std::fs::write(&path, expected).unwrap();
    let filesystem = LogicalFsReader::open(directory.path(), "logical").unwrap();
    assert_eq!(
        filesystem.read_capabilities(),
        FileSystemReadCapabilities {
            range: FileRangeMode::Unavailable,
            seek: FileSeekMode::Unavailable,
        }
    );
    assert_eq!(
        filesystem
            .read_file_range("evidence.txt", 0, 4)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::Unsupported
    );
    assert_eq!(
        filesystem
            .open_file_seekable("evidence.txt")
            .err()
            .unwrap()
            .kind(),
        std::io::ErrorKind::Unsupported
    );
    let mut actual = Vec::new();
    filesystem
        .open_file("evidence.txt")
        .unwrap()
        .read_to_end(&mut actual)
        .unwrap();
    assert_eq!(actual, expected);
    assert_eq!(std::fs::read(path).unwrap(), expected);
}

#[test]
fn committed_iso_declares_native_seek_and_keeps_file_positions_independent() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/iso/medium.iso");
    let original = std::fs::read(&path).unwrap();
    let filesystem = Iso9660Reader::open(&path).unwrap();
    assert_eq!(
        filesystem.read_capabilities(),
        FileSystemReadCapabilities {
            range: FileRangeMode::Unavailable,
            seek: FileSeekMode::Native,
        }
    );
    let mut first = filesystem
        .open_file_seekable("REPORT/DATA/VALUES.BIN")
        .unwrap();
    let mut second = filesystem
        .open_file_seekable("REPORT/DATA/VALUES.BIN")
        .unwrap();
    second.seek(SeekFrom::Start(1020)).unwrap();
    let mut suffix = [0u8; 8];
    second.read_exact(&mut suffix).unwrap();
    assert_eq!(suffix, [252, 253, 254, 255, 0, 1, 2, 3]);
    let mut prefix = [0u8; 4];
    first.read_exact(&mut prefix).unwrap();
    assert_eq!(prefix, [0, 1, 2, 3]);
    first.seek(SeekFrom::End(0)).unwrap();
    assert_eq!(first.read(&mut [0xff; 8]).unwrap(), 0);
    assert_eq!(
        filesystem
            .read_file_range("REPORT/DATA/VALUES.BIN", 0, 4)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::Unsupported
    );
    assert_eq!(std::fs::read(path).unwrap(), original);
}
