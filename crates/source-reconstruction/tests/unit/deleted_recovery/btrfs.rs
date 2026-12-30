use super::*;
use inspection::{BtrfsSnapshotInspection, BtrfsSubvol, SnapshotFile, SnapshotTree};

#[test]
fn snapshot_differences_keep_inodes_and_do_not_assign_deletion_times() {
    let file = SnapshotFile {
        inode: 1024,
        size: 128,
        mode: 0o100600,
    };
    let inspected = BtrfsSnapshotInspection {
        fsid: "a".repeat(32),
        generation: 40,
        trees: vec![SnapshotTree {
            snapshot: BtrfsSubvol {
                id: 257,
                name: "@snap-1".into(),
                tree_root_bytenr: 0x10_0000,
            },
            changes: vec![
                (
                    "/etc/config".into(),
                    file,
                    SnapshotChange::MissingFromCurrent,
                ),
                (
                    "/etc/hosts".into(),
                    file,
                    SnapshotChange::Resized { current_size: 64 },
                ),
                (
                    "/var/link".into(),
                    SnapshotFile {
                        inode: 1025,
                        mode: 0o120777,
                        ..file
                    },
                    SnapshotChange::MissingFromSnapshot { other_id: 258 },
                ),
            ],
        }],
        warnings: vec!["Snapshot count exceeded the inspection limit".into()],
    };
    let aggregate =
        map_snapshot_inspection("src-btrfs", 0, inspected, "2026-12-30T00:00:00Z".into());
    assert_eq!(aggregate.scan.state, "partial");
    assert_eq!(aggregate.scan.log_kind, "btrfs_snapshots");
    assert_eq!(aggregate.scan.candidate_count, 3);
    let records = aggregate.recoveries;
    assert_eq!(records[0].inode, "1024");
    assert_eq!(records[0].recovery_method, "btrfs_snapshot_only");
    assert_eq!(records[0].original_path.as_deref(), Some("/etc/config"));
    assert_ne!(records[0].id, records[1].id);
    assert_eq!(records[1].declared_size, 128);
    assert_eq!(
        records[1].recovery_method,
        "btrfs_snapshot_historical_version"
    );
    assert_eq!(records[2].entry_type.as_deref(), Some("symlink"));
    assert_eq!(records[2].recovery_method, "btrfs_snapshot_diff");
    assert!(records
        .iter()
        .all(|record| record.deleted_at_unix.is_none()));
}
