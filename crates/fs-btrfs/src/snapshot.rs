//! Compare files relative to each committed Btrfs tree root.

use crate::{reader::btrfs_error, BtrfsReader};
use btrfs_driver::{subvol::Subvolume, Filesystem};
use evidence_core::filesystem::{invalid_fs_data, is_special_directory_name};
use std::{collections::BTreeMap, io};

const MAX_INSPECTED_SNAPSHOTS: usize = 32;
const MAX_SNAPSHOT_NODES: usize = 1_000_000;
const MAX_SNAPSHOT_DIRECTORY_DEPTH: usize = 256;
const MAX_SNAPSHOT_PATH_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtrfsSubvol {
    pub id: u64,
    pub name: String,
    pub tree_root_bytenr: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotFile {
    pub inode: u64,
    pub mode: u32,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotChange {
    MissingFromCurrent,
    Resized { current_size: u64 },
    MissingFromSnapshot { other_id: u64 },
}

#[derive(Debug)]
pub struct SnapshotTree {
    pub snapshot: BtrfsSubvol,
    pub changes: Vec<(String, SnapshotFile, SnapshotChange)>,
}

#[derive(Debug)]
pub struct BtrfsSnapshotInspection {
    pub fsid: String,
    pub generation: u64,
    pub trees: Vec<SnapshotTree>,
    pub warnings: Vec<String>,
}

type Files = BTreeMap<String, SnapshotFile>;

impl BtrfsReader {
    pub fn list_snapshots(&self) -> io::Result<Vec<BtrfsSubvol>> {
        let subvolumes = self.filesystem.subvolumes().map_err(btrfs_error)?;
        Ok(subvolumes.into_iter().filter_map(snapshot).collect())
    }

    pub fn inspect_snapshots(&self) -> io::Result<BtrfsSnapshotInspection> {
        let mut snapshots = self.list_snapshots()?;
        let superblock = self.filesystem.superblock();
        let mut result = BtrfsSnapshotInspection {
            fsid: hex::encode(superblock.fsid),
            generation: superblock.generation,
            trees: Vec::new(),
            warnings: Vec::new(),
        };
        if self.has_unreplayed_log() {
            result.warnings.push(
                "Btrfs comparison covers committed trees only. The log has pending changes.".into(),
            );
        }
        if snapshots.len() > MAX_INSPECTED_SNAPSHOTS {
            result.warnings.push(format!(
                "Btrfs snapshot inspection capped at {MAX_INSPECTED_SNAPSHOTS} of {} snapshots",
                snapshots.len()
            ));
            snapshots.truncate(MAX_INSPECTED_SNAPSHOTS);
        }
        let mut snapshots = snapshots.into_iter();
        let Some(mut snapshot) = snapshots.next() else {
            return Ok(result);
        };
        let current = tree_files(&self.filesystem)?;
        let mut files = self.snapshot_files(&snapshot)?;
        let mut remaining = MAX_SNAPSHOT_NODES;
        loop {
            let next = snapshots
                .next()
                .map(|other| self.snapshot_files(&other).map(|files| (other, files)))
                .transpose()?;
            let changes = compare_files(
                files,
                &current,
                next.as_ref().map(|(other, files)| (other.id, files)),
            );
            remaining = remaining
                .checked_sub(changes.len())
                .ok_or_else(|| invalid_fs_data("too many Btrfs snapshot differences"))?;
            result.trees.push(SnapshotTree { snapshot, changes });
            let Some(pair) = next else { break };
            (snapshot, files) = pair;
        }
        Ok(result)
    }

    fn snapshot_files(&self, snapshot: &BtrfsSubvol) -> io::Result<Files> {
        let tree = self
            .filesystem
            .open_subvolume_at(snapshot.tree_root_bytenr)
            .map_err(btrfs_error)?;
        tree_files(&tree)
    }
}

fn snapshot(subvolume: Subvolume) -> Option<BtrfsSubvol> {
    if !subvolume.is_snapshot || subvolume.is_default() {
        return None;
    }
    Some(BtrfsSubvol {
        id: subvolume.id,
        name: String::from_utf8_lossy(&subvolume.name).into_owned(),
        tree_root_bytenr: subvolume.bytenr,
    })
}

fn tree_files(tree: &Filesystem) -> io::Result<Files> {
    let mut files = Files::new();
    let root = tree.root_inode().map_err(btrfs_error)?;
    let mut pending = vec![(root.ino, String::new(), 0usize)];
    let mut visited = 0;
    while let Some((inode, parent, depth)) = pending.pop() {
        if depth > MAX_SNAPSHOT_DIRECTORY_DEPTH {
            return Err(invalid_fs_data("Btrfs directory depth exceeded"));
        }
        for entry in tree.read_dir(inode).map_err(btrfs_error)? {
            // A nested subvolume has its own inode namespace and snapshot history.
            if !entry.is_inode() {
                continue;
            }
            let name = String::from_utf8_lossy(&entry.name);
            if is_special_directory_name(&name) {
                continue;
            }
            let path = format!("{parent}/{name}");
            visited += 1;
            if visited > MAX_SNAPSHOT_NODES || path.len() > MAX_SNAPSHOT_PATH_BYTES {
                return Err(invalid_fs_data("Btrfs tree exceeds inspection limits"));
            }
            let child = tree.read_inode(entry.ino).map_err(btrfs_error)?;
            if child.is_dir() {
                pending.push((child.ino, path, depth + 1));
            } else {
                let file = SnapshotFile {
                    inode: child.ino,
                    mode: child.mode,
                    size: child.size,
                };
                if files.insert(path, file).is_some() {
                    return Err(invalid_fs_data("ambiguous Btrfs snapshot path"));
                }
            }
        }
    }
    Ok(files)
}

fn compare_files(
    files: Files,
    current: &Files,
    next: Option<(u64, &Files)>,
) -> Vec<(String, SnapshotFile, SnapshotChange)> {
    files
        .into_iter()
        .filter_map(|(path, file)| {
            let change = match current.get(&path) {
                None => SnapshotChange::MissingFromCurrent,
                Some(now) if now.size != file.size => SnapshotChange::Resized {
                    current_size: now.size,
                },
                Some(_) => {
                    let (other_id, other) = next?;
                    if other.contains_key(&path) {
                        return None;
                    }
                    SnapshotChange::MissingFromSnapshot { other_id }
                }
            };
            Some((path, file, change))
        })
        .collect()
}

#[cfg(test)]
#[path = "../tests/unit/snapshot.rs"]
mod tests;
