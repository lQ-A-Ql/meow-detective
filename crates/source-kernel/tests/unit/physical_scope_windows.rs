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
