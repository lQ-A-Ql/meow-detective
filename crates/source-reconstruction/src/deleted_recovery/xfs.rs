use evidence_access::structure_access as inspection;
use persistence_source::repositories::DeletedRecoveryAggregate;
use persistence_source::repositories::DeletedRecoveryRecord;
use persistence_source::repositories::RecoveryIssueRecord;
use persistence_source::repositories::RecoveryRangeRecord;
use persistence_source::repositories::RecoveryScanRecord;

use super::identity::{sha256_hex, stable_id};
use super::source::RecoveryTarget;
use super::DeletedRecoveryError;

const PARSER_VERSION: &str = "xfs-log-v3";

pub(super) fn scan_xfs(
    data_source_id: &str,
    target: &RecoveryTarget,
    reader: Box<dyn evidence_core::EvidenceReader>,
    filesystem_offset: u64,
    started_at: String,
) -> Result<DeletedRecoveryAggregate, DeletedRecoveryError> {
    let filesystem = inspection::XfsReader::open(reader, filesystem_offset)?;
    let (snapshot, analysis) =
        inspection::inspect_xfs_recovery(&filesystem).map_err(map_xfs_error)?;
    let snapshot_identity = sha256_hex(&snapshot.bytes);
    let mut warnings = Vec::new();
    if !snapshot.complete {
        warnings.push(format!(
            "XFS log snapshot reached the {} byte safety limit; later records were not scanned",
            snapshot.byte_limit
        ));
    }
    let mut issues = analysis
        .issues
        .iter()
        .enumerate()
        .map(|(ordinal, issue)| issue_record(ordinal, issue))
        .collect::<Vec<_>>();
    if snapshot.complete {
        record_replay_outcome(
            filesystem.inspect_log_replay(&snapshot),
            &mut warnings,
            &mut issues,
        );
    }
    if !issues.is_empty() {
        warnings.push(format!(
            "{} XFS log record or operation issue(s) were retained for review",
            issues.len()
        ));
    }
    let transaction_count = analysis.transactions.len() as u64;
    let recoveries = analysis
        .deleted_file_candidates
        .into_iter()
        .filter_map(|candidate| {
            deleted_candidate_record(
                data_source_id,
                target.partition.partition_index,
                &snapshot_identity,
                &snapshot.bytes,
                candidate,
            )
        })
        .collect::<Vec<_>>();
    if recoveries.is_empty() {
        warnings.push(
            "No XFS log item proved both inode identity and deletion state; ordinary metadata updates were not treated as deleted files"
                .to_string(),
        );
    }
    let scan_id = stable_id(
        "recovery-scan",
        &[
            data_source_id,
            &target.partition.partition_index.to_string(),
            PARSER_VERSION,
            &snapshot_identity,
        ],
    );
    Ok(DeletedRecoveryAggregate {
        scan: RecoveryScanRecord {
            id: scan_id,
            data_source_id: data_source_id.to_string(),
            partition_index: target.partition.partition_index,
            filesystem_type: "xfs".to_string(),
            filesystem_uuid: Some(hex::encode(snapshot.geometry.fs_uuid)),
            parser_version: PARSER_VERSION.to_string(),
            log_kind: "internal_log".to_string(),
            snapshot_identity_sha256: snapshot_identity,
            state: if snapshot.complete && issues.is_empty() {
                "complete".to_string()
            } else {
                "partial".to_string()
            },
            transaction_count,
            candidate_count: recoveries.len() as u64,
            warnings,
            started_at,
            completed_at: chrono::Utc::now().to_rfc3339(),
        },
        recoveries,
        issues,
    })
}

fn deleted_candidate_record(
    data_source_id: &str,
    partition_index: u32,
    snapshot_identity: &str,
    snapshot: &[u8],
    candidate: inspection::XfsDeletedFileCandidate,
) -> Option<DeletedRecoveryRecord> {
    let inode = candidate.inode;
    let cycle = candidate.record_lsn >> 32;
    let inode_string = inode.to_string();
    let recovery_id = stable_id(
        "recovery",
        &[
            data_source_id,
            &partition_index.to_string(),
            snapshot_identity,
            &inode_string,
            &candidate.record_lsn.to_string(),
            &candidate.operation_index.to_string(),
        ],
    );
    let (recovery_method, proof_warning) = match candidate.proof {
        inspection::XfsDeletionProof::InodeCoreNlinkZero => (
            "xfs_logged_inode_nlink_zero",
            "The XFS log proves nlink=0 for this inode, but retained file extents remain unverified",
        ),
    };
    Some(DeletedRecoveryRecord {
        id: recovery_id,
        inode: inode_string,
        original_path: None,
        entry_type: candidate.mode.and_then(xfs_entry_type).map(str::to_string),
        mode: candidate.mode,
        mft_sequence: None,
        deleted_at_unix: None,
        declared_size: candidate.size,
        recoverable_bytes: 0,
        completeness: "metadata_only".to_string(),
        recovery_method: recovery_method.to_string(),
        confidence: 0.85,
        allocation_state: "unverified".to_string(),
        transaction_id: None,
        log_sequence: None,
        log_cycle: Some(cycle),
        content_md5: None,
        content_sha1: None,
        content_sha256: None,
        warnings: vec![proof_warning.to_string()],
        ranges: provenance_ranges(snapshot, &candidate.provenance)?,
    })
}

fn provenance_ranges(
    snapshot: &[u8],
    spans: &[inspection::XfsLogSourceSpan],
) -> Option<Vec<RecoveryRangeRecord>> {
    spans
        .iter()
        .enumerate()
        .map(|(ordinal, span)| {
            let start = usize::try_from(span.snapshot_offset).ok()?;
            let length = usize::try_from(span.length).ok()?;
            let end = start.checked_add(length)?;
            let bytes = snapshot.get(start..end)?;
            Some(RecoveryRangeRecord {
                ordinal: u32::try_from(ordinal).ok()?,
                range_role: "metadata".to_string(),
                source_kind: "filesystem".to_string(),
                logical_offset: span.snapshot_offset,
                source_offset: span.source_offset,
                physical_offset: None,
                length: span.length,
                allocation_state: "unverified".to_string(),
                sha256: Some(sha256_hex(bytes)),
            })
        })
        .collect()
}

fn issue_record(ordinal: usize, issue: &inspection::XfsLogIssue) -> RecoveryIssueRecord {
    let (severity, code) = match issue.kind {
        inspection::XfsLogIssueKind::ExternalLogUnsupported => {
            ("warning", "xfs.external_log_unsupported")
        }
        inspection::XfsLogIssueKind::InvalidGeometry => ("error", "xfs.invalid_geometry"),
        inspection::XfsLogIssueKind::InvalidRecord => ("error", "xfs.invalid_record"),
        inspection::XfsLogIssueKind::TruncatedRecord => ("error", "xfs.truncated_record"),
        inspection::XfsLogIssueKind::CycleMismatch => ("warning", "xfs.cycle_mismatch"),
        inspection::XfsLogIssueKind::ChecksumMismatch => ("error", "xfs.checksum_mismatch"),
        inspection::XfsLogIssueKind::InvalidOperation => ("error", "xfs.invalid_operation"),
        inspection::XfsLogIssueKind::DeletionEvidenceUnavailable => {
            ("warning", "xfs.deletion_evidence_unavailable")
        }
        inspection::XfsLogIssueKind::LimitReached => ("warning", "xfs.limit_reached"),
    };
    RecoveryIssueRecord {
        ordinal: ordinal as u32,
        severity: severity.to_string(),
        code: code.to_string(),
        message: issue.message.clone(),
        log_offset: issue
            .log_block
            .map(|block| block.saturating_mul(inspection::XLOG_BASIC_BLOCK_SIZE as u64)),
        sequence: None,
    }
}

fn record_replay_outcome(
    replay: Result<Option<inspection::XfsReplaySummary>, inspection::XfsLogError>,
    warnings: &mut Vec<String>,
    issues: &mut Vec<RecoveryIssueRecord>,
) {
    match replay {
        Ok(None) => {}
        Ok(Some(summary)) => {
            warnings.push(format!(
                "Read-only XFS replay processed {} committed transaction(s) and produced {} metadata patch(es)",
                summary.replayed_transactions, summary.metadata_patches
            ));
        }
        Err(error) => {
            issues.push(RecoveryIssueRecord {
                ordinal: issues.len() as u32,
                severity: "warning".to_string(),
                code: "xfs.log_replay_unavailable".to_string(),
                message: error.to_string(),
                log_offset: None,
                sequence: None,
            });
        }
    }
}

fn xfs_entry_type(mode: u16) -> Option<&'static str> {
    match mode & 0o170_000 {
        0o100_000 => Some("file"),
        0o040_000 => Some("directory"),
        0o120_000 => Some("symlink"),
        _ => None,
    }
}

fn map_xfs_error(error: inspection::XfsLogError) -> DeletedRecoveryError {
    match error {
        inspection::XfsLogError::Unsupported(issue) => {
            DeletedRecoveryError::Unsupported(issue.to_string())
        }
        inspection::XfsLogError::Io(error) => DeletedRecoveryError::Io(error),
        other => DeletedRecoveryError::Parser(other.to_string()),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/deleted_recovery/xfs.rs"]
mod tests;
