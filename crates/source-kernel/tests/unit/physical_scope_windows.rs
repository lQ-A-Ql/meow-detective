use super::*;

fn lock(path: &Path) -> PhysicalFile {
    let filesystem = filesystem(&File::open(path).unwrap()).unwrap();
    PhysicalFile::Locked(locked_window(path, &filesystem).unwrap())
}

#[test]
fn locked_window_rejects_writers_and_rename_until_release() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("backing.raw");
    std::fs::write(&path, b"physical read window").unwrap();
    let guard = lock(&path);
    assert_eq!(guard.identity().unwrap(), guard.identity().unwrap());
    assert_eq!(
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap_err()
            .raw_os_error(),
        Some(32)
    );
    assert!(std::fs::rename(&path, root.path().join("moved.raw")).is_err());
    drop(guard);
    assert!(OpenOptions::new().write(true).open(&path).is_ok());
    std::fs::rename(&path, root.path().join("moved.raw")).unwrap();
}

#[test]
fn separate_locked_windows_have_distinct_verification_epochs() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("backing.raw");
    std::fs::write(&path, b"physical read window").unwrap();
    let first = lock(&path).identity().unwrap();
    let second = lock(&path).identity().unwrap();
    assert_ne!(first, second);
}

#[test]
fn overlapping_locked_readers_share_identity_and_keep_writers_excluded_until_last_release() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("shared.raw");
    std::fs::write(&path, b"shared physical read window").unwrap();
    let first = lock(&path);
    let second = lock(&path.with_file_name("SHARED.RAW"));
    let identity = first.identity().unwrap();
    assert_eq!(second.identity().unwrap(), identity);
    drop(first);
    assert_eq!(second.identity().unwrap(), identity);
    assert!(OpenOptions::new().write(true).open(&path).is_err());
    assert!(std::fs::rename(&path, root.path().join("moved.raw")).is_err());
    drop(second);
    assert!(OpenOptions::new().write(true).open(&path).is_ok());
    let next = lock(&path);
    assert_ne!(next.identity().unwrap(), identity);
}

#[test]
fn native_usn_observation_detects_closed_rewrites_with_preserved_metadata() {
    use std::io::Write;

    let parent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-native-usn-identity");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let path = root.path().join("source.raw");
    std::fs::write(&path, b"original bytes!!").unwrap();
    let (metadata, mut previous) = file_observation(&path).unwrap();
    assert_eq!(previous.first(), Some(&2));
    assert_eq!(previous.len(), 57);
    assert_eq!(file_identity(&path).unwrap(), previous);
    let modified = metadata.modified().unwrap();
    let created = metadata.created().ok();
    for value in [0x21, 0x42, 0x63, 0x84] {
        let mut writer = OpenOptions::new().write(true).open(&path).unwrap();
        writer.write_all(&[value; 16]).unwrap();
        writer.sync_all().unwrap();
        writer
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
        drop(writer);
        let (current_metadata, current) = file_observation(&path).unwrap();
        assert_eq!(current_metadata.len(), metadata.len());
        assert_eq!(current_metadata.modified().unwrap(), modified);
        assert_eq!(current_metadata.created().ok(), created);
        assert_eq!(current.len(), 57);
        assert_eq!(&current[1..25], &previous[1..25]);
        assert_ne!(&current[49..57], &previous[49..57]);
        assert_eq!(file_identity(&path).unwrap(), current);
        previous = current;
    }
}

#[test]
fn native_observation_refuses_an_existing_writer_and_succeeds_after_close() {
    let parent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-native-usn-identity");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let path = root.path().join("source.raw");
    std::fs::write(&path, b"native identity").unwrap();
    let writer = OpenOptions::new().write(true).open(&path).unwrap();
    assert_eq!(
        file_observation(&path).unwrap_err().raw_os_error(),
        Some(32)
    );
    drop(writer);
    let (metadata, identity) = file_observation(&path).unwrap();
    assert_eq!(metadata.len(), 15);
    assert_eq!(identity.first(), Some(&2));
    assert_eq!(identity.len(), 57);
}

#[test]
fn native_missing_usn_allows_capture_and_never_matches_a_known_sequence() {
    use std::io::Read;

    let parent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-native-usn-identity");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let path = root.path().join("source.raw");
    let contents = b"synthetic RAW";
    std::fs::write(&path, contents).unwrap();
    let observe = |sequence| file_observation_with(&path, |_, _| Ok(sequence));
    let (metadata, absent) = observe(None).unwrap();
    assert_eq!(metadata.len(), contents.len() as u64);
    assert_eq!(&absent[49..57], &0_i64.to_le_bytes());

    let file = PhysicalFile::open(&path).unwrap();
    let mut bytes = Vec::new();
    file.as_file().read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, contents);
    let reread = change_identity(file.as_file(), |_, _| Ok(None)).unwrap();
    assert_eq!(reread.bytes, absent);
    drop(file);

    let known = observe(Some(123)).unwrap().1;
    assert_eq!(&known[..49], &absent[..49]);
    assert_ne!(known, absent);
    assert_ne!(observe(Some(124)).unwrap().1, known);
    std::fs::write(&path, b"a different size").unwrap();
    assert_ne!(observe(None).unwrap().1, absent);
}

#[test]
fn native_missing_usn_warns_once_per_read_scope_admission() {
    use std::cell::Cell;

    use super::super::PhysicalScope;

    let parent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-native-usn-identity");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let paths = [
        root.path().join("first.raw"),
        root.path().join("second.raw"),
    ];
    for path in &paths {
        std::fs::write(path, b"backing file").unwrap();
    }
    let warnings = Cell::new(0);
    let warn = || warnings.set(warnings.get() + 1);
    let observe_missing = |file: &PhysicalFile| change_identity(file.as_file(), |_, _| Ok(None));
    let read_missing_identity =
        |file: &PhysicalFile| observe_missing(file).map(|identity| identity.bytes);

    let known_scope = PhysicalScope::acquire_with(
        &paths,
        |file| change_identity(file.as_file(), |_, _| Ok(Some(123))),
        warn,
    )
    .unwrap();
    assert_eq!(warnings.get(), 0);
    assert_eq!(
        known_scope
            .validate_with(read_missing_identity)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(warnings.get(), 0);
    drop(known_scope);

    let scope = PhysicalScope::acquire_with(&paths, observe_missing, warn).unwrap();
    assert_eq!(warnings.get(), 1);
    for _ in 0..4 {
        scope.validate_with(read_missing_identity).unwrap();
        for (path, (_, expected)) in paths.iter().zip(&scope.files) {
            let (_, identity) = file_observation_with(path, |_, _| Ok(None)).unwrap();
            assert_eq!(&identity, expected);
        }
    }
    assert_eq!(warnings.get(), 1);
    drop(scope);

    let _next_scope = PhysicalScope::acquire_with(&paths, observe_missing, warn).unwrap();
    assert_eq!(warnings.get(), 2);
}

#[test]
#[ignore = "requires FORENSICS_FAT_EXFAT_ROOT on an actual FAT/exFAT filesystem"]
fn fat_metadata_preserves_native_reads_and_verification_epochs_remain_window_bound() {
    use std::{
        fs::FileTimes,
        io::{Read, Write},
        path::PathBuf,
    };

    let fixture_root = PathBuf::from(
        std::env::var_os("FORENSICS_FAT_EXFAT_ROOT").expect("set FAT/exFAT fixture root"),
    );
    let root = tempfile::tempdir_in(fixture_root).unwrap();
    let path = root.path().join("backing.raw");
    std::fs::write(&path, b"original bytes!!").unwrap();
    assert!(matches!(
        filesystem(&File::open(&path).unwrap()).unwrap().as_str(),
        "exFAT" | "FAT" | "FAT32"
    ));
    let native_metadata = file_identity(&path).unwrap();
    assert_eq!(
        native_metadata,
        locked_identity(&File::open(&path).unwrap()).unwrap()
    );
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let first = PhysicalFile::open(&path).unwrap();
    assert!(matches!(first, PhysicalFile::Locked(_)));
    let serialized_epoch = serde_json::to_vec(&first.identity().unwrap()).unwrap();
    let mut reader = File::open(&path).unwrap();
    let mut bytes = [0; 16];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"original bytes!!");
    drop(reader);
    assert_eq!(
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap_err()
            .raw_os_error(),
        Some(32)
    );
    assert!(std::fs::rename(&path, root.path().join("moved.raw")).is_err());
    drop(first);
    let mut writer = OpenOptions::new().write(true).open(&path).unwrap();
    writer.write_all(b"changed bytes!!!").unwrap();
    writer.sync_all().unwrap();
    writer
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    drop(writer);
    assert_eq!(file_identity(&path).unwrap(), native_metadata);
    let second = PhysicalFile::open(&path).unwrap();
    assert_ne!(
        serde_json::to_vec(&second.identity().unwrap()).unwrap(),
        serialized_epoch
    );
    let mut reader = File::open(&path).unwrap();
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"changed bytes!!!");
}
