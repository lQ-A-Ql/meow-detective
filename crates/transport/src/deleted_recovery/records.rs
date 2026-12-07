use domain::deleted_recovery as model;

use crate::proto::meow::recovery::deleted::v1 as wire;

pub(super) fn scan(value: model::DeletedRecoveryScan) -> wire::DeletedRecoveryScan {
    wire::DeletedRecoveryScan {
        id: value.id,
        data_source_id: value.data_source_id,
        partition_index: value.partition_index,
        filesystem_type: value.filesystem_type,
        filesystem_uuid: value.filesystem_uuid,
        parser_version: value.parser_version,
        log_kind: value.log_kind,
        snapshot_identity_sha256: value.snapshot_identity_sha256,
        state: match value.state {
            model::RecoveryScanState::Complete => wire::RecoveryScanState::Complete,
            model::RecoveryScanState::Partial => wire::RecoveryScanState::Partial,
            model::RecoveryScanState::Failed => wire::RecoveryScanState::Failed,
        } as i32,
        transaction_count: value.transaction_count,
        candidate_count: value.candidate_count,
        warnings: value.warnings,
        started_at: value.started_at,
        completed_at: value.completed_at,
        issues: value.issues.into_iter().map(issue).collect(),
    }
}

pub(super) fn recovery(value: model::DeletedFileRecovery) -> wire::DeletedFileRecovery {
    wire::DeletedFileRecovery {
        id: value.id,
        data_source_id: value.data_source_id,
        partition_index: value.partition_index,
        filesystem_type: value.filesystem_type,
        filesystem_uuid: value.filesystem_uuid,
        inode: value.inode,
        original_path: value.original_path,
        entry_type: value.entry_type,
        mode: value.mode.map(u32::from),
        mft_sequence: value.mft_sequence.map(u32::from),
        deleted_at_unix: value.deleted_at_unix,
        declared_size: value.declared_size,
        recoverable_bytes: value.recoverable_bytes,
        completeness: match value.completeness {
            model::RecoveryCompleteness::MetadataOnly => wire::RecoveryCompleteness::MetadataOnly,
            model::RecoveryCompleteness::Partial => wire::RecoveryCompleteness::Partial,
            model::RecoveryCompleteness::Complete => wire::RecoveryCompleteness::Complete,
        } as i32,
        allocation_state: allocation(value.allocation_state) as i32,
        recovery_method: value.recovery_method,
        confidence: value.confidence,
        transaction_id: value.transaction_id,
        log_sequence: value.log_sequence,
        log_cycle: value.log_cycle,
        content_md5: value.content_md5,
        content_sha1: value.content_sha1,
        content_sha256: value.content_sha256,
        provenance_ranges: value.provenance_ranges.into_iter().map(range).collect(),
        warnings: value.warnings,
    }
}

fn allocation(value: model::RecoveryAllocationState) -> wire::RecoveryAllocationState {
    match value {
        model::RecoveryAllocationState::Unverified => wire::RecoveryAllocationState::Unverified,
        model::RecoveryAllocationState::Free => wire::RecoveryAllocationState::Free,
        model::RecoveryAllocationState::Allocated => wire::RecoveryAllocationState::Allocated,
        model::RecoveryAllocationState::PartiallyOverwritten => {
            wire::RecoveryAllocationState::PartiallyOverwritten
        }
    }
}

fn range(value: model::RecoveryProvenanceRange) -> wire::RecoveryProvenanceRange {
    wire::RecoveryProvenanceRange {
        ordinal: value.ordinal,
        range_role: value.range_role,
        source_kind: value.source_kind,
        logical_offset: value.logical_offset,
        source_offset: value.source_offset,
        physical_offset: value.physical_offset,
        length: value.length,
        allocation_state: allocation(value.allocation_state) as i32,
        sha256: value.sha256,
    }
}

fn issue(value: model::RecoveryIssue) -> wire::RecoveryIssue {
    wire::RecoveryIssue {
        ordinal: value.ordinal,
        severity: match value.severity {
            model::RecoveryIssueSeverity::Info => wire::RecoveryIssueSeverity::Info,
            model::RecoveryIssueSeverity::Warning => wire::RecoveryIssueSeverity::Warning,
            model::RecoveryIssueSeverity::Error => wire::RecoveryIssueSeverity::Error,
        } as i32,
        code: value.code,
        message: value.message,
        log_offset: value.log_offset,
        sequence: value.sequence,
    }
}
