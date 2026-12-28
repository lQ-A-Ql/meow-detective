use std::fs;

use artifact_storage::{content_address, safe_relative_path, ArtifactStorageError, ArtifactStore};
use tempfile::tempdir;

#[test]
fn writes_reads_and_verifies_content_addressed_object() {
    let root = tempdir().unwrap();
    let store = ArtifactStore::new(root.path()).unwrap();
    let bytes = b"forensic artifact";
    let stored = store.put_bytes(bytes).unwrap();
    assert!(!stored.reused);
    assert_eq!(stored.length, bytes.len() as u64);
    assert_eq!(store.read(&stored.address).unwrap(), bytes);
    assert_eq!(store.verify(&stored.address).unwrap(), bytes.len() as u64);
    assert!(stored.path.ends_with(format!(
        "{}/{}/{}",
        &stored.address.as_str()[..2],
        &stored.address.as_str()[2..4],
        stored.address
    )));
}

#[test]
fn reuses_identical_object_and_rejects_conflicting_existing_object() {
    let root = tempdir().unwrap();
    let store = ArtifactStore::new(root.path()).unwrap();
    let first = store.put_bytes(b"same bytes").unwrap();
    let second = store.put_bytes(b"same bytes").unwrap();
    assert!(second.reused);
    assert_eq!(first.path, second.path);

    fs::write(&first.path, b"tampered").unwrap();
    let error = store.put_bytes(b"same bytes").unwrap_err();
    assert!(matches!(error, ArtifactStorageError::ObjectConflict { .. }));
}

#[test]
fn concurrent_publications_verify_the_same_object_and_remove_staging_files() {
    let root = tempdir().unwrap();
    let store = ArtifactStore::new(root.path()).unwrap();
    let bytes = b"shared object";
    let address = content_address(bytes);
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let other = scope.spawn(|| {
            start.wait();
            store.put_bytes(bytes).unwrap()
        });
        start.wait();
        let first = store.write(&address, bytes).unwrap();
        let second = other.join().unwrap();
        assert_ne!(first.reused, second.reused);
        assert_eq!(first.path, second.path);
        assert_eq!(store.read(&address).unwrap(), bytes);
    });
    let blocked = content_address(b"blocked");
    let parent = store.object_path(&blocked).parent().unwrap().to_owned();
    fs::create_dir_all(parent.parent().unwrap()).unwrap();
    fs::write(&parent, b"not a directory").unwrap();
    assert!(store.write(&blocked, b"blocked").is_err());
    assert_eq!(fs::read(parent).unwrap(), b"not a directory");
    assert_eq!(
        fs::read_dir(store.objects_root().join(".staging"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn detects_tampering_when_reading() {
    let root = tempdir().unwrap();
    let store = ArtifactStore::new(root.path()).unwrap();
    let stored = store.put_bytes(b"immutable").unwrap();
    fs::write(&stored.path, b"changed").unwrap();
    let error = store.read(&stored.address).unwrap_err();
    assert!(matches!(error, ArtifactStorageError::DigestMismatch { .. }));
}

#[test]
fn rejects_absolute_and_parent_relative_paths() {
    let root = tempdir().unwrap();
    assert!(safe_relative_path(root.path(), "nested/file.bin").is_ok());
    assert!(safe_relative_path(root.path(), "../outside.bin").is_err());
    assert!(safe_relative_path(root.path(), r"nested\outside.bin").is_err());
    assert!(safe_relative_path(root.path(), r"C:\outside.bin").is_err());
}

#[test]
fn content_address_is_stable() {
    assert_eq!(
        content_address(b"").as_str(),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn explicit_address_write_rejects_wrong_content() {
    let root = tempdir().unwrap();
    let store = ArtifactStore::new(root.path()).unwrap();
    let address = content_address(b"expected");
    let error = store.write(&address, b"different").unwrap_err();
    assert!(matches!(error, ArtifactStorageError::DigestMismatch { .. }));
    assert_eq!(store.write(&address, b"expected").unwrap().address, address);
}
#[test]
fn streaming_writer_publishes_once_and_cleans_abandoned_files() {
    use std::io::Write;
    let root = tempfile::tempdir().unwrap();
    let store = artifact_storage::ArtifactStore::new(root.path()).unwrap();
    let mut writer = store.writer().unwrap();
    writer.write_all(b"first ").unwrap();
    writer.write_all(b"second").unwrap();
    let object = writer.finish().unwrap();
    assert_eq!(
        object.address,
        artifact_storage::content_address(b"first second")
    );
    assert_eq!(object.length, 12);
    assert_eq!(store.read(&object.address).unwrap(), b"first second");
    let mut abandoned = store.writer().unwrap();
    abandoned.write_all(b"unpublished").unwrap();
    drop(abandoned);
    assert_eq!(
        std::fs::read_dir(store.objects_root().join(".staging"))
            .unwrap()
            .count(),
        0
    );
}
