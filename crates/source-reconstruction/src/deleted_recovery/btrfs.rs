use std::{path::Path, sync::atomic::AtomicBool};

use evidence_access::structure_access::{self as inspection, SnapshotChange};
use persistence_source::repositories::{
    DeletedRecoveryAggregate, DeletedRecoveryRecord, RecoveryScanRecord,
};
use sha2::{Digest, Sha256};

use super::{identity::stable_id, source::RecoveryTarget, DeletedRecoveryError};

const PARSER_VERSION: &str = "btrfs-snapshot-v1";

pub(super) fn scan_btrfs(
    data_source_id: &str,
    target: &RecoveryTarget,
    reader: Box<dyn evidence_core::EvidenceReader>,
    filesystem_offset: u64,
    started_at: String,
) -> Result<DeletedRecoveryAggregate, DeletedRecoveryError> {
    let filesystem = inspection::BtrfsReader::open(reader, filesystem_offset)?;
    scan_btrfs_reader(data_source_id, target, &filesystem, started_at)
}

pub(super) fn scan_btrfs_pool(
    data_source_id: &str,
    target: &RecoveryTarget,
    descriptor_path: &Path,
    started_at: String,
) -> Result<DeletedRecoveryAggregate, DeletedRecoveryError> {
    let plan = evidence_access::storage_pools::read_btrfs_pool_descriptor(descriptor_path)
        .map_err(|error| DeletedRecoveryError::Unsupported(error.to_string()))?;
    let filesystem =
        evidence_access::storage_pools::open_btrfs_pool_filesystem(&plan, &AtomicBool::new(false))
            .map_err(|error| DeletedRecoveryError::Unsupported(error.to_string()))?;
    scan_btrfs_reader(data_source_id, target, &filesystem, started_at)
}

fn scan_btrfs_reader(
    data_source_id: &str,
    target: &RecoveryTarget,
    filesystem: &inspection::BtrfsReader,
    started_at: String,
) -> Result<DeletedRecoveryAggregate, DeletedRecoveryError> {
    let inspected = filesystem
        .inspect_snapshots()
        .map_err(|error| DeletedRecoveryError::Parser(error.to_string()))?;
    Ok(map_snapshot_inspection(
        data_source_id,
        target.partition.partition_index,
        inspected,
        started_at,
    ))
}

fn map_snapshot_inspection(
    data_source_id: &str,
    partition_index: u32,
    inspected: inspection::BtrfsSnapshotInspection,
    started_at: String,
) -> DeletedRecoveryAggregate {
    let mut identity = Sha256::new();
    identity.update(inspected.fsid.as_bytes());
    identity.update(inspected.generation.to_be_bytes());
    for tree in &inspected.trees {
        identity.update(tree.snapshot.id.to_be_bytes());
        identity.update(tree.snapshot.tree_root_bytenr.to_be_bytes());
    }
    let snapshot_identity = hex::encode(identity.finalize());
    let scan_id = stable_id(
        "recovery-scan",
        &[
            data_source_id,
            &partition_index.to_string(),
            PARSER_VERSION,
            &snapshot_identity,
        ],
    );
    let mut warnings = inspected.warnings;
    let state = if warnings.is_empty() {
        "complete"
    } else {
        "partial"
    };
    let snapshot_count = inspected.trees.len() as u64;
    if snapshot_count == 0 {
        warnings.push("No Btrfs snapshots were found on this volume".into());
    }
    let mut recoveries = Vec::new();
    for tree in inspected.trees {
        for (path, file, change) in tree.changes {
            recoveries.push(snapshot_record(
                &scan_id,
                &tree.snapshot,
                path,
                file,
                change,
            ));
        }
    }
    DeletedRecoveryAggregate {
        scan: RecoveryScanRecord {
            id: scan_id,
            data_source_id: data_source_id.into(),
            partition_index,
            filesystem_type: "btrfs".into(),
            filesystem_uuid: Some(inspected.fsid),
            parser_version: PARSER_VERSION.into(),
            log_kind: "btrfs_snapshots".into(),
            snapshot_identity_sha256: snapshot_identity,
            state: state.into(),
            transaction_count: snapshot_count,
            candidate_count: recoveries.len() as u64,
            warnings,
            started_at,
            completed_at: chrono::Utc::now().to_rfc3339(),
        },
        recoveries,
        issues: Vec::new(),
    }
}

fn snapshot_record(
    scan_id: &str,
    snapshot: &inspection::BtrfsSubvol,
    path: String,
    file: inspection::SnapshotFile,
    change: SnapshotChange,
) -> DeletedRecoveryRecord {
    let (method, confidence, difference) = match change {
        SnapshotChange::MissingFromCurrent => (
            "btrfs_snapshot_only",
            0.95,
            "path absent from the committed top-level subvolume".to_string(),
        ),
        SnapshotChange::Resized { current_size } => (
            "btrfs_snapshot_historical_version",
            0.85,
            format!(
                "size {} differs from top-level size {current_size}",
                file.size
            ),
        ),
        SnapshotChange::MissingFromSnapshot { other_id } => (
            "btrfs_snapshot_diff",
            0.90,
            format!("path absent from snapshot {other_id}"),
        ),
    };
    let mode = u16::try_from(file.mode).ok();
    let entry_type = match file.mode & 0o170000 {
        0o100000 => Some("file"),
        0o120000 => Some("symlink"),
        _ => None,
    };
    let id = stable_id(
        "recovery",
        &[scan_id, &snapshot.id.to_string(), method, &path],
    );
    DeletedRecoveryRecord {
        id,
        inode: file.inode.to_string(),
        original_path: Some(path),
        entry_type: entry_type.map(str::to_string),
        mode,
        mft_sequence: None,
        deleted_at_unix: None,
        declared_size: file.size,
        recoverable_bytes: 0,
        completeness: "metadata_only".into(),
        recovery_method: method.into(),
        confidence,
        allocation_state: "unverified".into(),
        transaction_id: None,
        log_sequence: None,
        log_cycle: None,
        content_md5: None,
        content_sha1: None,
        content_sha256: None,
        warnings: vec![format!(
            "Btrfs snapshot '{}' (id={}, tree_root={}), {difference}",
            snapshot.name, snapshot.id, snapshot.tree_root_bytenr
        )],
        ranges: Vec::new(),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/deleted_recovery/btrfs.rs"]
mod tests;
