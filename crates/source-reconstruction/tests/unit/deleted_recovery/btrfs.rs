use super::*;
use evidence_core::filesystem::fs_node;

fn subvol(id: u64, name: &str, bytenr: u64) -> inspection::BtrfsSubvol {
    inspection::BtrfsSubvol {
        id,
        name: name.to_string(),
        root_dirid: 256,
        tree_root_bytenr: bytenr,
    }
}

fn file_node(path: &str, size: u64, mode: u32) -> evidence_core::filesystem::FsNode {
    let mut node = fs_node(
        path.rsplit('/').next().unwrap_or(path),
        false,
        size,
        None,
        chrono::DateTime::from_timestamp(1_700_000_000, 0),
        None,
    );
    node.path = path.to_string();
    node.unix_mode = Some(mode);
    node
}

#[test]
fn maps_btrfs_snapshot_deletions_changes_and_diffs_with_dedup() {
    let older = subvol(257, "@snap-1", 0x10_0000);
    let newer = subvol(258, "@snap-2", 0x20_0000);
    let deleted = file_node("etc/secret.conf", 128, 0o100600);
    let diff_only = file_node("var/old.log", 256, 0o100644);
    let inspected = inspection::BtrfsSnapshotInspection {
        snapshots: vec![older.clone(), newer.clone()],
        deleted_files: vec![(older.clone(), deleted.clone())],
        changed_files: vec![(
            newer.clone(),
            inspection::SnapshotFileChange {
                path: "etc/hosts".to_string(),
                old_size: 40,
                new_size: 80,
            },
        )],
        inter_snapshot_removed: vec![
            (older.clone(), newer.clone(), deleted),
            (older, newer, diff_only),
        ],
        warnings: Vec::new(),
    };

    let aggregate =
        map_snapshot_inspection("src-btrfs", 0, inspected, "2026-12-30T00:00:00Z".into());
    assert_eq!(aggregate.scan.filesystem_type, "btrfs");
    assert_eq!(aggregate.scan.parser_version, "btrfs-snapshot-v1");
    assert_eq!(aggregate.scan.log_kind, "btrfs_snapshots");
    assert_eq!(aggregate.scan.transaction_count, 2);
    assert_eq!(aggregate.recoveries.len(), 3);
    assert_eq!(
        aggregate.recoveries[0].recovery_method,
        "btrfs_snapshot_deleted"
    );
    assert_eq!(
        aggregate.recoveries[0].original_path.as_deref(),
        Some("/etc/secret.conf")
    );
    assert_eq!(aggregate.recoveries[0].deleted_at_unix, Some(1_700_000_000));
    assert_eq!(
        aggregate.recoveries[1].recovery_method,
        "btrfs_snapshot_historical_version"
    );
    assert_eq!(aggregate.recoveries[1].declared_size, 40);
    assert_eq!(
        aggregate.recoveries[2].recovery_method,
        "btrfs_snapshot_diff"
    );
    assert_eq!(
        aggregate.recoveries[2].original_path.as_deref(),
        Some("/var/old.log")
    );
}
