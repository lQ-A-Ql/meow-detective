use super::super::audit::BitLockerAudit;
use super::super::{audit, BitLockerRuntimeContext};
use super::{inspect_bitlocker_volume, BitLockerServiceError};
use std::time::Duration;
const LOCK_DRAIN_TIMEOUT: Duration = Duration::from_secs(30);
use domain::bitlocker::BitLockerVolumeStatus;
use domain::{CaseId, DataSourceId};
use persistence_sqlite::{CaseWriteAccess, CaseWriteSession};

pub fn lock_bitlocker_volume(
    case_conn: &mut CaseWriteSession,
    source: &super::super::source::BitLockerSource,
    runtimes: BitLockerRuntimeContext<'_>,
) -> Result<BitLockerVolumeStatus, BitLockerServiceError> {
    source.scope.with_case_fence(case_conn, |case_conn| {
        lock_volume(case_conn, source, runtimes)
    })
}

fn lock_volume(
    case_conn: &(impl CaseWriteAccess + ?Sized),
    source: &super::super::source::BitLockerSource,
    runtimes: BitLockerRuntimeContext<'_>,
) -> Result<BitLockerVolumeStatus, BitLockerServiceError> {
    let case_id = &source.case_id;
    let data_source_id = &source.source.id;
    let partition_index = source.partition_index();
    let before = inspect_bitlocker_volume(source, runtimes)?;
    let drained = runtimes
        .preview_runtime
        .retire_source_preview_only_and_drain(&case_id.0, &data_source_id.0, LOCK_DRAIN_TIMEOUT)?;
    if !drained {
        let _ = runtimes
            .preview_runtime
            .reactivate_source(&case_id.0, &data_source_id.0);
        audit_lock(
            case_conn,
            case_id,
            data_source_id,
            partition_index,
            &before,
            "timeout",
        );
        return Err(BitLockerServiceError::DrainTimeout);
    }
    let invalidated = source.validate().and_then(|()| {
        runtimes
            .bitlocker_runtime
            .invalidate_partition(&case_id.0, &data_source_id.0, partition_index as usize)
            .map_err(Into::into)
    });
    let reactivated = runtimes
        .preview_runtime
        .reactivate_source(&case_id.0, &data_source_id.0);
    invalidated?;
    reactivated?;
    audit_lock(
        case_conn,
        case_id,
        data_source_id,
        partition_index,
        &before,
        "success",
    );
    Ok(BitLockerVolumeStatus {
        unlocked: false,
        plaintext_filesystem: None,
        ..before
    })
}

fn audit_lock(
    case_conn: &(impl CaseWriteAccess + ?Sized),
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    partition_index: u32,
    status: &BitLockerVolumeStatus,
    outcome: &str,
) {
    audit::record(
        case_conn,
        BitLockerAudit {
            case_id: &case_id.0,
            data_source_id: &data_source_id.0,
            partition_index,
            metadata_fingerprint: Some(&status.metadata_fingerprint),
            operation: "lock",
            outcome,
            error_code: (outcome == "timeout").then_some("BITLOCKER_LOCK_TIMEOUT"),
            extra_details: None,
        },
    );
}
