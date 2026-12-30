//! Bounded Btrfs snapshot enumeration and differential inspection.

use std::collections::{HashMap, HashSet};
use std::io;

use evidence_core::filesystem::{FileSystemReader, FsNode};
use fs_btrfs::{snapshot::SnapshotFileChange, BtrfsReader, BtrfsSubvol};

const MAX_INSPECTED_SNAPSHOTS: usize = 32;
const MAX_DEFAULT_TREE_NODES: usize = 1_000_000;
const MAX_DEFAULT_TREE_DEPTH: usize = 256;

/// Summary of non-default Btrfs snapshots compared against the default
/// subvolume and consecutive snapshot pairs.
#[derive(Debug, Clone)]
pub struct BtrfsSnapshotInspection {
    pub snapshots: Vec<BtrfsSubvol>,
    pub deleted_files: Vec<(BtrfsSubvol, FsNode)>,
    pub changed_files: Vec<(BtrfsSubvol, SnapshotFileChange)>,
    pub inter_snapshot_removed: Vec<(BtrfsSubvol, BtrfsSubvol, FsNode)>,
    pub warnings: Vec<String>,
}

/// Enumerate non-default Btrfs snapshots and identify deleted or modified
/// files relative to the current default subvolume and consecutive snapshots.
pub fn inspect_btrfs_snapshots(fs: &BtrfsReader) -> io::Result<BtrfsSnapshotInspection> {
    let mut snapshots = fs.list_snapshots()?;
    snapshots.sort_by_key(|subvol| subvol.id);
    let mut warnings = Vec::new();
    if snapshots.len() > MAX_INSPECTED_SNAPSHOTS {
        warnings.push(format!(
            "Btrfs snapshot inspection capped at {MAX_INSPECTED_SNAPSHOTS} of {} snapshots",
            snapshots.len()
        ));
        snapshots.truncate(MAX_INSPECTED_SNAPSHOTS);
    }
    if snapshots.is_empty() {
        return Ok(BtrfsSnapshotInspection {
            snapshots,
            deleted_files: Vec::new(),
            changed_files: Vec::new(),
            inter_snapshot_removed: Vec::new(),
            warnings,
        });
    }

    let current_files = collect_default_files(fs, &mut warnings)?;
    let mut deleted_files = Vec::new();
    let mut changed_files = Vec::new();
    let mut seen_deleted = HashSet::new();
    let mut seen_changed = HashSet::new();

    for snapshot in &snapshots {
        let nodes = fs.read_snapshot(snapshot.id)?;
        for node in nodes {
            if node.is_dir {
                continue;
            }
            let normalized = normalize_rel_path(&node.path);
            match current_files.get(&normalized) {
                None => {
                    if seen_deleted.insert((snapshot.id, normalized)) {
                        deleted_files.push((snapshot.clone(), node));
                    }
                }
                Some(&current_size) if current_size != node.size => {
                    if seen_changed.insert((snapshot.id, normalized)) {
                        changed_files.push((
                            snapshot.clone(),
                            SnapshotFileChange {
                                path: node.path,
                                old_size: node.size,
                                new_size: current_size,
                            },
                        ));
                    }
                }
                Some(_) => {}
            }
        }
    }

    let mut inter_snapshot_removed = Vec::new();
    for pair in snapshots.windows(2) {
        let diff = fs.diff_snapshots(pair[0].id, pair[1].id)?;
        for removed in diff.removed {
            if removed.is_dir {
                continue;
            }
            inter_snapshot_removed.push((pair[0].clone(), pair[1].clone(), removed));
        }
    }

    Ok(BtrfsSnapshotInspection {
        snapshots,
        deleted_files,
        changed_files,
        inter_snapshot_removed,
        warnings,
    })
}

fn collect_default_files(
    fs: &BtrfsReader,
    warnings: &mut Vec<String>,
) -> io::Result<HashMap<String, u64>> {
    let mut files = HashMap::new();
    let mut visited = 0usize;
    let mut pending = vec![(String::new(), 0usize)];
    while let Some((path, depth)) = pending.pop() {
        if depth > MAX_DEFAULT_TREE_DEPTH {
            warnings.push(format!(
                "Btrfs default tree traversal skipped entries deeper than {MAX_DEFAULT_TREE_DEPTH}"
            ));
            continue;
        }
        let query_path = if path.is_empty() { "/" } else { path.as_str() };
        let children = fs.list_children(query_path)?;
        for child in children {
            visited += 1;
            if visited > MAX_DEFAULT_TREE_NODES {
                warnings.push(format!(
                    "Btrfs default tree scan reached the {MAX_DEFAULT_TREE_NODES} node safety limit"
                ));
                return Ok(files);
            }
            let normalized = normalize_rel_path(&child.path);
            if child.is_dir {
                pending.push((normalized, depth + 1));
            } else {
                files.insert(normalized, child.size);
            }
        }
    }
    Ok(files)
}

fn normalize_rel_path(path: &str) -> String {
    path.trim_start_matches('/').to_string()
}
