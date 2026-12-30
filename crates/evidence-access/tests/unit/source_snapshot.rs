use std::{
    fs::{FileTimes, OpenOptions},
    io::Write,
    path::PathBuf,
};

use super::SourceSnapshot;

fn workspace() -> tempfile::TempDir {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-source-native-identity");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[test]
fn captured_member_lengths_remain_available_without_opening_the_members() {
    let root = workspace();
    let first = root.path().join("first.raw");
    let empty = root.path().join("empty.raw");
    std::fs::write(&first, b"member bytes").unwrap();
    std::fs::write(&empty, []).unwrap();
    let first = first.canonicalize().unwrap();
    let empty = empty.canonicalize().unwrap();
    let snapshot = SourceSnapshot::capture(&[first.clone(), empty.clone()]).unwrap();
    std::fs::remove_file(&first).unwrap();
    std::fs::remove_file(&empty).unwrap();
    assert_eq!(snapshot.member_length(&first), Some(12));
    assert_eq!(snapshot.member_length(&empty), Some(0));
    assert_eq!(snapshot.member_length(&root.path().join("unknown")), None);
    assert!(snapshot.contains(&empty));
}

#[test]
fn serialized_snapshot_preserves_native_identity_and_rejects_same_metadata_rewrite() {
    let root = workspace();
    let path = root.path().join("source.raw");
    std::fs::write(&path, b"original bytes!!").unwrap();
    let snapshot = SourceSnapshot::capture(std::slice::from_ref(&path)).unwrap();
    assert!(snapshot
        .metadata_identity()
        .starts_with("metadata-blake3-v3:"));
    let json = serde_json::to_vec(&snapshot).unwrap();
    let restored: SourceSnapshot = serde_json::from_slice(&json).unwrap();
    assert_eq!(restored, snapshot);
    restored.validate().unwrap();
    let before = std::fs::metadata(&path).unwrap();
    let modified = before.modified().unwrap();
    let mut writer = OpenOptions::new().write(true).open(&path).unwrap();
    writer.write_all(b"changed bytes!!!").unwrap();
    writer.sync_all().unwrap();
    writer
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    drop(writer);
    let after = std::fs::metadata(&path).unwrap();
    assert_eq!(after.len(), before.len());
    assert_eq!(after.modified().unwrap(), modified);
    assert_eq!(after.created().ok(), before.created().ok());
    assert_eq!(
        snapshot.validate().unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    assert_eq!(
        restored.validate().unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    let current = SourceSnapshot::capture(std::slice::from_ref(&path)).unwrap();
    assert_ne!(current.metadata_identity(), snapshot.metadata_identity());
}

#[test]
fn merged_snapshot_keeps_each_native_member_identity_across_serialization() {
    let root = workspace();
    let first = root.path().join("first.raw");
    let second = root.path().join("second.raw");
    std::fs::write(&first, b"first member").unwrap();
    std::fs::write(&second, b"second member").unwrap();
    let snapshots = [
        SourceSnapshot::capture(std::slice::from_ref(&first)).unwrap(),
        SourceSnapshot::capture(std::slice::from_ref(&second)).unwrap(),
    ];
    let merged = SourceSnapshot::merged(&snapshots);
    let restored: SourceSnapshot =
        serde_json::from_slice(&serde_json::to_vec(&merged).unwrap()).unwrap();
    assert_eq!(merged, restored);
    assert_eq!(restored.paths().count(), 2);
    restored.validate().unwrap();
    let modified = std::fs::metadata(&second).unwrap().modified().unwrap();
    let mut writer = OpenOptions::new().write(true).open(&second).unwrap();
    writer.write_all(b"changed bytes").unwrap();
    writer.sync_all().unwrap();
    writer
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    drop(writer);
    snapshots[0].validate().unwrap();
    assert!(snapshots[1].validate().is_err());
    assert!(merged.validate().is_err());
    assert!(restored.validate().is_err());
}
