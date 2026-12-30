use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use evidence_access::structure_access as inspection;
use persistence_source::repositories::{
    DeletedRecoveryAggregate, DeletedRecoveryRecord, RecoveryScanRecord,
};

use super::identity::{sha256_hex, stable_id};
use super::source::RecoveryTarget;
use super::DeletedRecoveryError;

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
    let cancel = AtomicBool::new(false);
    let filesystem = evidence_access::storage_pools::open_btrfs_pool_filesystem(&plan, &cancel)
        .map_err(|error| DeletedRecoveryError::Unsupported(error.to_string()))?;
    scan_btrfs_reader(data_source_id, target, &filesystem, started_at)
}

fn scan_btrfs_reader(
    data_source_id: &str,
    target: &RecoveryTarget,
    filesystem: &inspection::BtrfsReader,
    started_at: String,
) -> Result<DeletedRecoveryAggregate, DeletedRecoveryError> {
    let inspected = inspection::inspect_btrfs_snapshots(filesystem)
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
    let canonical = inspected
        .snapshots
        .iter()
        .map(|subvol| format!("{}:{}:{}", subvol.id, subvol.name, subvol.tree_root_bytenr))
        .collect::<Vec<_>>()
        .join("\n");
    let snapshot_identity = sha256_hex(canonical.as_bytes());
    let mut warnings = inspected.warnings;
    if inspected.snapshots.is_empty() {
        warnings.push("No non-default Btrfs snapshots were found on this volume".to_string());
    }
    let mut recoveries = Vec::new();
    let mut seen = HashSet::<(u64, String)>::new();
    collect_deleted_records(
        data_source_id,
        partition_index,
        &snapshot_identity,
        &inspected.deleted_files,
        &mut seen,
        &mut recoveries,
    );
    collect_changed_records(
        data_source_id,
        partition_index,
        &snapshot_identity,
        &inspected.changed_files,
        &mut seen,
        &mut recoveries,
    );
    collect_inter_snapshot_records(
        data_source_id,
        partition_index,
        &snapshot_identity,
        &inspected.inter_snapshot_removed,
        &mut seen,
        &mut recoveries,
    );
    let scan_id = stable_id(
        "recovery-scan",
        &[
            data_source_id,
            &partition_index.to_string(),
            PARSER_VERSION,
            &snapshot_identity,
        ],
    );
    DeletedRecoveryAggregate {
        scan: RecoveryScanRecord {
            id: scan_id,
            data_source_id: data_source_id.to_string(),
            partition_index,
            filesystem_type: "btrfs".to_string(),
            filesystem_uuid: None,
            parser_version: PARSER_VERSION.to_string(),
            log_kind: "btrfs_snapshots".to_string(),
            snapshot_identity_sha256: snapshot_identity,
            state: "complete".to_string(),
            transaction_count: inspected.snapshots.len() as u64,
            candidate_count: recoveries.len() as u64,
            warnings,
            started_at,
            completed_at: chrono::Utc::now().to_rfc3339(),
        },
        recoveries,
        issues: Vec::new(),
    }
}

fn collect_deleted_records(
    data_source_id: &str,
    partition_index: u32,
    snapshot_identity: &str,
    entries: &[(inspection::BtrfsSubvol, evidence_core::filesystem::FsNode)],
    seen: &mut HashSet<(u64, String)>,
    out: &mut Vec<DeletedRecoveryRecord>,
) {
    for (subvol, node) in entries {
        let path = normalize_display_path(&node.path);
        if !seen.insert((subvol.id, path.clone())) {
            continue;
        }
        let id = stable_id(
            "recovery",
            &[
                data_source_id,
                &partition_index.to_string(),
                snapshot_identity,
                &subvol.id.to_string(),
                "deleted",
                &path,
            ],
        );
        out.push(DeletedRecoveryRecord {
            id,
            inode: format!("subvol:{}:{path}", subvol.id),
            original_path: Some(path),
            entry_type: Some("file".to_string()),
            mode: node.unix_mode.and_then(|mode| u16::try_from(mode).ok()),
            mft_sequence: None,
            deleted_at_unix: node
                .modified_at
                .and_then(|ts| u64::try_from(ts.timestamp()).ok()),
            declared_size: node.size,
            recoverable_bytes: 0,
            completeness: "metadata_only".to_string(),
            recovery_method: "btrfs_snapshot_deleted".to_string(),
            confidence: 0.95,
            allocation_state: "unverified".to_string(),
            transaction_id: Some(subvol.id.to_string()),
            log_sequence: Some(subvol.tree_root_bytenr),
            log_cycle: None,
            content_md5: None,
            content_sha1: None,
            content_sha256: None,
            warnings: vec![format!(
                "File present in Btrfs snapshot '{}' (id={}, tree_root={}) is missing from the default subvolume",
                subvol.name, subvol.id, subvol.tree_root_bytenr
            )],
            ranges: Vec::new(),
        });
    }
}

fn collect_changed_records(
    data_source_id: &str,
    partition_index: u32,
    snapshot_identity: &str,
    entries: &[(inspection::BtrfsSubvol, inspection::SnapshotFileChange)],
    seen: &mut HashSet<(u64, String)>,
    out: &mut Vec<DeletedRecoveryRecord>,
) {
    for (subvol, change) in entries {
        let path = normalize_display_path(&change.path);
        if !seen.insert((subvol.id, path.clone())) {
            continue;
        }
        let id = stable_id(
            "recovery",
            &[
                data_source_id,
                &partition_index.to_string(),
                snapshot_identity,
                &subvol.id.to_string(),
                "changed",
                &path,
            ],
        );
        out.push(DeletedRecoveryRecord {
            id,
            inode: format!("subvol:{}:{path}", subvol.id),
            original_path: Some(path),
            entry_type: Some("file".to_string()),
            mode: None,
            mft_sequence: None,
            deleted_at_unix: None,
            declared_size: change.old_size,
            recoverable_bytes: 0,
            completeness: "metadata_only".to_string(),
            recovery_method: "btrfs_snapshot_historical_version".to_string(),
            confidence: 0.85,
            allocation_state: "unverified".to_string(),
            transaction_id: Some(subvol.id.to_string()),
            log_sequence: Some(subvol.tree_root_bytenr),
            log_cycle: None,
            content_md5: None,
            content_sha1: None,
            content_sha256: None,
            warnings: vec![format!(
                "Snapshot '{}' (id={}, tree_root={}) size {} differs from current size {}",
                subvol.name, subvol.id, subvol.tree_root_bytenr, change.old_size, change.new_size
            )],
            ranges: Vec::new(),
        });
    }
}

fn collect_inter_snapshot_records(
    data_source_id: &str,
    partition_index: u32,
    snapshot_identity: &str,
    entries: &[(
        inspection::BtrfsSubvol,
        inspection::BtrfsSubvol,
        evidence_core::filesystem::FsNode,
    )],
    seen: &mut HashSet<(u64, String)>,
    out: &mut Vec<DeletedRecoveryRecord>,
) {
    for (older, newer, node) in entries {
        let path = normalize_display_path(&node.path);
        if !seen.insert((older.id, path.clone())) {
            continue;
        }
        let id = stable_id(
            "recovery",
            &[
                data_source_id,
                &partition_index.to_string(),
                snapshot_identity,
                &older.id.to_string(),
                &newer.id.to_string(),
                "diff",
                &path,
            ],
        );
        out.push(DeletedRecoveryRecord {
            id,
            inode: format!("subvol:{}:{path}", older.id),
            original_path: Some(path),
            entry_type: Some("file".to_string()),
            mode: node.unix_mode.and_then(|mode| u16::try_from(mode).ok()),
            mft_sequence: None,
            deleted_at_unix: node
                .modified_at
                .and_then(|ts| u64::try_from(ts.timestamp()).ok()),
            declared_size: node.size,
            recoverable_bytes: 0,
            completeness: "metadata_only".to_string(),
            recovery_method: "btrfs_snapshot_diff".to_string(),
            confidence: 0.90,
            allocation_state: "unverified".to_string(),
            transaction_id: Some(older.id.to_string()),
            log_sequence: Some(older.tree_root_bytenr),
            log_cycle: None,
            content_md5: None,
            content_sha1: None,
            content_sha256: None,
            warnings: vec![format!(
                "Removed between Btrfs snapshot '{}' (id={}, tree_root={}) and '{}' (id={})",
                older.name, older.id, older.tree_root_bytenr, newer.name, newer.id
            )],
            ranges: Vec::new(),
        });
    }
}

fn normalize_display_path(path: &str) -> String {
    format!("/{}", path.trim_start_matches('/'))
}

#[cfg(test)]
#[path = "../../tests/unit/deleted_recovery/btrfs.rs"]
mod tests;
