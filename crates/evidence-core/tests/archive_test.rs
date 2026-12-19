use evidence_core::{
    ArchiveFsReader, FileRangeMode, FileSeekMode, FileSystemReadCapabilities, FileSystemReader,
};
use flate2::write::GzEncoder;
use flate2::Compression;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use tar::{Builder, Header};

fn workspace() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/filesystem-capabilities/archives");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn append_file(builder: &mut Builder<impl Write>, path: &str, data: &[u8]) {
    let mut header = Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder.append_data(&mut header, path, data).unwrap();
}

fn append_directory(builder: &mut Builder<impl Write>, path: &str) {
    let mut header = Header::new_gnu();
    header.set_entry_type(tar::EntryType::Directory);
    header.set_size(0);
    header.set_cksum();
    builder
        .append_data(&mut header, path, std::io::empty())
        .unwrap();
}

fn append_symlink(builder: &mut Builder<impl Write>, path: &str, target: &str) {
    let mut header = Header::new_gnu();
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_size(0);
    header.set_link_name(target).unwrap();
    header.set_cksum();
    builder
        .append_data(&mut header, path, std::io::empty())
        .unwrap();
}

fn write_tar(path: &Path, gzip: bool) {
    if gzip {
        let file = File::create(path).unwrap();
        let encoder = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(encoder);
        append_file(&mut builder, "nested/readme.txt", b"archive contents");
        append_symlink(&mut builder, "nested/link.txt", "readme.txt");
        builder.finish().unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    } else {
        let file = File::create(path).unwrap();
        let mut builder = Builder::new(file);
        append_file(&mut builder, "nested/readme.txt", b"archive contents");
        append_symlink(&mut builder, "nested/link.txt", "readme.txt");
        builder.finish().unwrap();
    }
}

#[test]
fn catalog_tar_charges_index_and_directory_results() {
    use std::io;
    use std::sync::Arc;

    let temp = workspace();
    for gzip in [false, true] {
        let path = temp.path().join(if gzip {
            "evidence.tar.gz"
        } else {
            "evidence.tar"
        });
        write_tar(&path, gzip);
        let mut scratch_calls = 0;
        let mut index_charges = Vec::new();
        let reader = ArchiveFsReader::open_for_catalog(
            &path,
            "evidence",
            Arc::default(),
            None,
            &mut |bytes| {
                index_charges.push(bytes);
                Ok(())
            },
            &mut |_| {
                scratch_calls += 1;
                Ok(None)
            },
        )
        .unwrap();
        assert_eq!(scratch_calls, 0);
        assert!(index_charges.len() >= 6);
        assert!(index_charges.iter().all(|bytes| *bytes > 0));
        let reject = &mut |_| Err(io::Error::from(io::ErrorKind::WouldBlock));
        let error = reader
            .list_catalog_children(
                "nested",
                &mut evidence_core::filesystem::CatalogMemory::new(reject, &mut |_| Ok(None)),
            )
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        let error = ArchiveFsReader::open_for_catalog(
            &path,
            "evidence",
            Arc::default(),
            None,
            reject,
            &mut |_| Ok(None),
        )
        .err()
        .expect("index growth must require admission");
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }
}

#[test]
fn catalog_single_gzip_does_not_reserve_tar_scratch() {
    use std::sync::Arc;
    let temp = workspace();
    let path = temp.path().join("evidence.txt.gz");
    let mut encoder = GzEncoder::new(File::create(&path).unwrap(), Compression::default());
    encoder.write_all(b"payload").unwrap();
    encoder.finish().unwrap();
    let mut index_bytes = 0;
    let reader = ArchiveFsReader::open_for_catalog(
        &path,
        "evidence",
        Arc::default(),
        None,
        &mut |bytes| {
            index_bytes += bytes;
            Ok(())
        },
        &mut |_| panic!("single gzip has no TAR extension parser"),
    )
    .unwrap();
    assert!(index_bytes > 0);
    assert_eq!(reader.list_children("").unwrap()[0].name, "evidence.txt");
}

#[test]
fn catalog_tar_admits_long_names_before_reading_extension_data() {
    use std::io;
    use std::sync::Arc;

    let temp = workspace();
    let filename = format!("{}.txt", "a".repeat(150));
    let mut builder = Builder::new(Vec::new());
    append_file(&mut builder, &filename, b"first");
    append_file(&mut builder, &filename.replace('a', "b"), b"second");
    let raw = builder.into_inner().unwrap();
    for gzip in [false, true] {
        let path = temp
            .path()
            .join(if gzip { "long.tar.gz" } else { "long.tar" });
        if gzip {
            let mut encoder = GzEncoder::new(File::create(&path).unwrap(), Compression::default());
            encoder.write_all(&raw).unwrap();
            encoder.finish().unwrap();
        } else {
            std::fs::write(&path, &raw).unwrap();
        }
        let mut charges = Vec::new();
        let reader = ArchiveFsReader::open_for_catalog(
            &path,
            "long",
            Arc::default(),
            None,
            &mut |_| Ok(()),
            &mut |bytes| {
                charges.push(bytes);
                Ok(None)
            },
        )
        .unwrap();
        assert_eq!(charges, [filename.len() + 1; 2]);
        assert_eq!(reader.list_children("").unwrap()[0].name, filename);
        let error = ArchiveFsReader::open_for_catalog(
            &path,
            "long",
            Arc::default(),
            None,
            &mut |_| panic!("entry must not be indexed after admission failure"),
            &mut |_| Err(io::ErrorKind::WouldBlock.into()),
        )
        .err()
        .expect("extension admission must be enforced");
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }
}

#[test]
fn tar_reader_indexes_implicit_directories_and_reads_ranges() {
    let temp = workspace();
    let path = temp.path().join("evidence.tar");
    write_tar(&path, false);

    let reader = ArchiveFsReader::open(&path, "evidence.tar").unwrap();
    assert_eq!(
        reader.read_capabilities(),
        FileSystemReadCapabilities {
            range: FileRangeMode::BoundedRandom,
            seek: FileSeekMode::Native,
        }
    );
    let root = reader.root().unwrap();
    assert!(root.is_dir);
    let children = reader.list_children("").unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].name, "nested");
    assert!(children[0].is_dir);

    let nested = reader.list_children("nested").unwrap();
    assert_eq!(nested.len(), 2);
    assert!(nested.iter().any(|entry| entry.name == "readme.txt"));
    assert!(nested.iter().any(|entry| entry.name == "link.txt"));

    let mut content = String::new();
    reader
        .open_file("nested/readme.txt")
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert_eq!(content, "archive contents");
    assert_eq!(
        reader.read_file_range("nested/readme.txt", 8, 8).unwrap(),
        b"contents"
    );

    let mut seekable = reader.open_file_seekable("nested/readme.txt").unwrap();
    seekable.seek(SeekFrom::Start(8)).unwrap();
    let mut suffix = String::new();
    seekable.read_to_string(&mut suffix).unwrap();
    assert_eq!(suffix, "contents");
    assert!(reader.open_file("nested/link.txt").is_err());
}

#[test]
fn gzip_tar_reader_supports_seek_and_range_without_unpacking() {
    let temp = workspace();
    let path = temp.path().join("evidence.tar.gz");
    write_tar(&path, true);

    let reader = ArchiveFsReader::open(&path, "evidence.tar.gz").unwrap();
    assert_eq!(
        reader.read_capabilities(),
        FileSystemReadCapabilities {
            range: FileRangeMode::DecodePrefix,
            seek: FileSeekMode::DecodeReplay,
        }
    );
    let mut content = Vec::new();
    reader
        .open_file("nested/readme.txt")
        .unwrap()
        .read_to_end(&mut content)
        .unwrap();
    assert_eq!(content, b"archive contents");
    assert_eq!(
        reader.read_file_range("nested/readme.txt", 0, 7).unwrap(),
        b"archive"
    );
    let mut seekable = reader.open_file_seekable("nested/readme.txt").unwrap();
    seekable.seek(SeekFrom::End(-8)).unwrap();
    let mut suffix = Vec::new();
    seekable.read_to_end(&mut suffix).unwrap();
    assert_eq!(suffix, b"contents");
}

#[test]
fn gzip_single_file_is_presented_as_one_logical_file() {
    let temp = workspace();
    let path = temp.path().join("notes.txt.gz");
    let file = File::create(&path).unwrap();
    let mut encoder = GzEncoder::new(file, Compression::default());
    encoder.write_all(b"compressed notes").unwrap();
    encoder.finish().unwrap();

    let reader = ArchiveFsReader::open(&path, "notes.txt.gz").unwrap();
    assert_eq!(
        reader.read_capabilities(),
        FileSystemReadCapabilities {
            range: FileRangeMode::DecodePrefix,
            seek: FileSeekMode::DecodeReplay,
        }
    );
    let children = reader.list_children("").unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].name, "notes.txt");
    assert_eq!(children[0].size, 16);
    assert_eq!(
        reader.read_file_range("notes.txt", 11, 5).unwrap(),
        b"notes"
    );
}

#[test]
fn gzip_single_file_rejects_truncated_isize_metadata() {
    let temp = workspace();
    let path = temp.path().join("notes.txt.gz");
    let file = File::create(&path).unwrap();
    let mut encoder = GzEncoder::new(file, Compression::default());
    encoder.write_all(b"compressed notes").unwrap();
    encoder.finish().unwrap();

    let mut bytes = std::fs::read(&path).unwrap();
    let footer_start = bytes.len() - 4;
    bytes[footer_start..].copy_from_slice(&1u32.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();

    let error = match ArchiveFsReader::open(&path, "notes.txt.gz") {
        Ok(_) => panic!("truncated gzip ISIZE was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn gzip_single_file_reads_all_members() {
    let temp = workspace();
    let path = temp.path().join("multi.txt.gz");
    let mut first = GzEncoder::new(Vec::new(), Compression::default());
    first.write_all(b"first ").unwrap();
    let first = first.finish().unwrap();
    let mut second = GzEncoder::new(Vec::new(), Compression::default());
    second.write_all(b"member").unwrap();
    let second = second.finish().unwrap();
    let mut bytes = first;
    bytes.extend(second);
    std::fs::write(&path, bytes).unwrap();

    let reader = ArchiveFsReader::open(&path, "multi.txt.gz").unwrap();
    let entry = reader.list_children("").unwrap();
    assert_eq!(entry[0].size, 12);
    let mut content = String::new();
    reader
        .open_file("multi.txt")
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert_eq!(content, "first member");
}

#[test]
fn gzip_tar_reader_reads_all_members() {
    let temp = workspace();
    let path = temp.path().join("multi.tar.gz");
    let mut tar_bytes = Vec::new();
    {
        let mut builder = Builder::new(&mut tar_bytes);
        append_file(&mut builder, "member.txt", b"multi tar");
        builder.finish().unwrap();
    }
    let split = tar_bytes.len() / 2;
    let mut first = GzEncoder::new(Vec::new(), Compression::default());
    first.write_all(&tar_bytes[..split]).unwrap();
    let first = first.finish().unwrap();
    let mut second = GzEncoder::new(Vec::new(), Compression::default());
    second.write_all(&tar_bytes[split..]).unwrap();
    let second = second.finish().unwrap();
    let mut gzip_bytes = first;
    gzip_bytes.extend(second);
    std::fs::write(&path, gzip_bytes).unwrap();

    let reader = ArchiveFsReader::open(&path, "multi.tar.gz").unwrap();
    let mut content = String::new();
    reader
        .open_file("member.txt")
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert_eq!(content, "multi tar");
}

#[test]
fn archive_paths_are_rejected_before_indexing() {
    let temp = workspace();
    let path = temp.path().join("unsafe.tar");
    let file = File::create(&path).unwrap();
    let mut builder = Builder::new(file);
    append_file(&mut builder, "safe.txt", b"blocked");
    builder.finish().unwrap();

    let mut bytes = std::fs::read(&path).unwrap();
    bytes[..100].fill(0);
    let unsafe_path = b"../escape.txt";
    bytes[..unsafe_path.len()].copy_from_slice(unsafe_path);
    bytes[148..156].fill(b' ');
    let checksum: u32 = bytes[..512].iter().map(|byte| *byte as u32).sum();
    let checksum_field = format!("{checksum:06o}  ");
    bytes[148..156].copy_from_slice(checksum_field.as_bytes());
    std::fs::write(&path, bytes).unwrap();

    let error = match ArchiveFsReader::open(&path, "unsafe.tar") {
        Ok(_) => panic!("unsafe archive path was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn archive_rejects_file_parent_conflicts() {
    let temp = workspace();
    let path = temp.path().join("conflict.tar");
    let file = File::create(&path).unwrap();
    let mut builder = Builder::new(file);
    append_file(&mut builder, "node", b"file");
    append_file(&mut builder, "node/child.txt", b"child");
    builder.finish().unwrap();

    let error = match ArchiveFsReader::open(&path, "conflict.tar") {
        Ok(_) => panic!("parent conflict accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn archive_accepts_dot_root_directory_entries() {
    let temp = workspace();
    let path = temp.path().join("dot-root.tar");
    let file = File::create(&path).unwrap();
    let mut builder = Builder::new(file);
    append_directory(&mut builder, "./");
    append_file(&mut builder, "./nested.txt", b"root entry");
    builder.finish().unwrap();

    let reader = ArchiveFsReader::open(&path, "dot-root.tar").unwrap();
    let children = reader.list_children("").unwrap();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].name, "nested.txt");
}

#[test]
fn archive_rejects_duplicate_paths_instead_of_overwriting_evidence() {
    let temp = workspace();
    let path = temp.path().join("duplicate.tar");
    let file = File::create(&path).unwrap();
    let mut builder = Builder::new(file);
    append_file(&mut builder, "same.txt", b"first");
    append_file(&mut builder, "same.txt", b"second");
    builder.finish().unwrap();

    let error = match ArchiveFsReader::open(&path, "duplicate.tar") {
        Ok(_) => panic!("duplicate archive path was accepted"),
        Err(error) => error,
    };
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn archive_cached_open_reuses_the_index_for_an_unchanged_source() {
    let temp = workspace();
    let path = temp.path().join("cached.tar");
    let file = File::create(&path).unwrap();
    let mut builder = Builder::new(file);
    append_file(&mut builder, "cached.txt", b"cached");
    builder.finish().unwrap();

    let first = ArchiveFsReader::open_cached(&path, "cached.tar").unwrap();
    let second = ArchiveFsReader::open_cached(&path, "cached.tar").unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &second));
}

#[test]
fn tar_and_gzip_control_preserves_timeout_and_cancellation_for_actual_archives() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    let workspace =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-workspaces/archive-control");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::tempdir_in(workspace).unwrap();
    for (name, gzip) in [("evidence.tar", false), ("evidence.tar.gz", true)] {
        write_tar(&directory.path().join(name), gzip);
    }
    let mut gzip = GzEncoder::new(
        File::create(directory.path().join("evidence.txt.gz")).unwrap(),
        Compression::default(),
    );
    gzip.write_all(b"compressed evidence").unwrap();
    gzip.finish().unwrap();
    for (name, entry) in [
        ("evidence.tar", "nested/readme.txt"),
        ("evidence.tar.gz", "nested/readme.txt"),
        ("evidence.txt.gz", "evidence.txt"),
    ] {
        let path = directory.path().join(name);
        let cancel = Arc::new(AtomicBool::new(false));
        let expired = ArchiveFsReader::open_with_control(&path, name, cancel.clone(), Some(1))
            .err()
            .unwrap();
        assert_eq!(expired.kind(), std::io::ErrorKind::TimedOut);
        let reader = ArchiveFsReader::open_with_control(&path, name, cancel.clone(), None).unwrap();
        let mut stream = reader.open_file(entry).unwrap();
        let mut seekable = reader.open_file_seekable(entry).unwrap();
        let mut buffer = [0u8; 8];
        assert!(stream.read(&mut buffer).unwrap() > 0);
        cancel.store(true, Ordering::Release);
        assert_eq!(
            stream.read(&mut buffer).unwrap_err().kind(),
            std::io::ErrorKind::Interrupted
        );
        assert_eq!(
            seekable.seek(SeekFrom::Start(1)).unwrap_err().kind(),
            std::io::ErrorKind::Interrupted
        );
        assert_eq!(
            reader.list_children("").unwrap_err().kind(),
            std::io::ErrorKind::Interrupted
        );
        assert_eq!(
            reader.read_file_range(entry, 1, 4).unwrap_err().kind(),
            std::io::ErrorKind::Interrupted
        );
        assert_eq!(
            reader.open_file(entry).err().unwrap().kind(),
            std::io::ErrorKind::Interrupted
        );
    }
}

#[test]
fn tar_native_ranges_preserve_random_positions_and_declared_entry_end() {
    let directory = workspace();
    let path = directory.path().join("ranges.tar");
    let expected = (0..262_151)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    {
        let mut builder = Builder::new(File::create(&path).unwrap());
        append_file(&mut builder, "evidence.bin", &expected);
        append_file(&mut builder, "after.bin", b"next entry");
        builder.finish().unwrap();
    }
    let original = std::fs::read(&path).unwrap();
    let filesystem = ArchiveFsReader::open(&path, "ranges.tar").unwrap();
    for (offset, length) in [
        (131_071, 67),
        (3, 19),
        (expected.len() as u64 - 7, 4096),
        (0, 0),
        (expected.len() as u64, 512),
        (u64::MAX, 512),
    ] {
        let start = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(expected.len());
        let end = start.saturating_add(length).min(expected.len());
        assert_eq!(
            filesystem
                .read_file_range("evidence.bin", offset, length)
                .unwrap(),
            expected[start..end]
        );
    }
    assert_eq!(
        filesystem.read_file_range("after.bin", 0, 64).unwrap(),
        b"next entry"
    );
    assert_eq!(
        filesystem
            .read_file_range("missing.bin", 0, 1)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::NotFound
    );
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
fn gzip_replay_preserves_backward_reads_and_range_boundaries() {
    let directory = workspace();
    let expected = b"compressed evidence bytes";
    let tar_path = directory.path().join("ranges.tar.gz");
    {
        let encoder = GzEncoder::new(File::create(&tar_path).unwrap(), Compression::default());
        let mut builder = Builder::new(encoder);
        append_file(&mut builder, "evidence.bin", expected);
        builder.finish().unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let single_path = directory.path().join("evidence.bin.gz");
    {
        let mut encoder =
            GzEncoder::new(File::create(&single_path).unwrap(), Compression::default());
        encoder.write_all(expected).unwrap();
        encoder.finish().unwrap();
    }
    for path in [tar_path, single_path] {
        let original = std::fs::read(&path).unwrap();
        let filesystem = ArchiveFsReader::open(&path, "compressed").unwrap();
        let mut file = filesystem.open_file_seekable("evidence.bin").unwrap();
        for (offset, length) in [(14usize, 8usize), (0, 10), (expected.len() - 3, 32)] {
            file.seek(SeekFrom::Start(offset as u64)).unwrap();
            let mut bytes = Vec::new();
            file.by_ref()
                .take(length as u64)
                .read_to_end(&mut bytes)
                .unwrap();
            let end = offset.saturating_add(length).min(expected.len());
            assert_eq!(bytes, expected[offset..end]);
            assert_eq!(
                filesystem
                    .read_file_range("evidence.bin", offset as u64, length)
                    .unwrap(),
                expected[offset..end]
            );
        }
        assert!(filesystem
            .read_file_range("evidence.bin", u64::MAX, 32)
            .unwrap()
            .is_empty());
        assert_eq!(std::fs::read(path).unwrap(), original);
    }
}
