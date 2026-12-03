use super::*;

fn lock(path: &Path) -> PhysicalFile {
    PhysicalFile {
        file: OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)
            .unwrap(),
        lock_epoch: Some(uuid::Uuid::new_v4()),
    }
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
    assert!(first.lock_epoch.is_some());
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
