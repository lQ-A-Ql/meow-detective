use std::path::Path;

use domain::CaseId;
use persistence_sqlite::repositories::bitlocker_restore_intent_repo::{
    BitLockerRestoreIntentRepo, BitLockerRestoreStatus,
};
use persistence_sqlite::{CaseWriteAccess, CaseWriteSession};

use super::{
    persistence::restore_persisted_bitlocker_key_for_fingerprint, BitLockerRuntimeContext,
    BitLockerServiceError,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BitLockerRestoreSummary {
    pub attempted: usize,
    pub restored: usize,
    pub failed: usize,
    pub disabled: usize,
}

/// Restores only volumes explicitly enabled after a verified unlock. A failure
/// is isolated to its volume so opening a case never depends on a credential.
pub fn restore_enabled_bitlocker_volumes(
    case_conn: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &CaseId,
    runtimes: BitLockerRuntimeContext<'_>,
) -> Result<BitLockerRestoreSummary, BitLockerServiceError> {
    let intents = BitLockerRestoreIntentRepo::new(&*case_conn).list_enabled_for_case(case_id)?;
    let mut summary = BitLockerRestoreSummary::default();
    for intent in intents {
        summary.attempted += 1;
        let mut restore = || {
            let (revision, _) =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    case_conn,
                )
                .current(&case_id.0, &intent.data_source_id.0)?;
            let source = super::resolve_bitlocker_volume(
                case_conn,
                case_root,
                &revision,
                intent.partition_index,
            )?;
            source.scope.with_case_fence(case_conn, |case_conn| {
                restore_persisted_bitlocker_key_for_fingerprint(
                    case_conn,
                    &source,
                    Some(&intent.metadata_fingerprint),
                    runtimes,
                )
            })
        };
        match restore() {
            Ok(_) => {
                record_status(
                    &*case_conn,
                    &intent.data_source_id,
                    intent.partition_index,
                    BitLockerRestoreStatus::Restored,
                    None,
                );
                summary.restored += 1;
            }
            Err(error) => {
                let status = restore_failure_status(&error);
                record_status(
                    &*case_conn,
                    &intent.data_source_id,
                    intent.partition_index,
                    status,
                    stable_error_code(&error),
                );
                if status == BitLockerRestoreStatus::Disabled {
                    summary.disabled += 1;
                } else {
                    summary.failed += 1;
                }
                tracing::warn!(
                    data_source_id = intent.data_source_id.0,
                    partition_index = intent.partition_index,
                    error_code = stable_error_code(&error),
                    "BitLocker volume was not restored while opening the case"
                );
            }
        }
    }
    Ok(summary)
}

fn restore_failure_status(error: &BitLockerServiceError) -> BitLockerRestoreStatus {
    match error {
        BitLockerServiceError::StoredKeyNotFound
        | BitLockerServiceError::PersistedKeyFingerprintMismatch
        | BitLockerServiceError::PartitionNotFound { .. }
        | BitLockerServiceError::NotBitLocker { .. }
        | BitLockerServiceError::UnsupportedSourceKind { .. }
        | BitLockerServiceError::UnsupportedFilesystem(_)
        | BitLockerServiceError::Volume(volume_bitlocker::BitLockerError::PersistedKeyInvalid {
            ..
        })
        | BitLockerServiceError::KeyStore(super::BitLockerKeyStoreError::Unsupported)
        | BitLockerServiceError::KeyStore(super::BitLockerKeyStoreError::CorruptBlob(_)) => {
            BitLockerRestoreStatus::Disabled
        }
        _ => BitLockerRestoreStatus::Failed,
    }
}

fn stable_error_code(error: &BitLockerServiceError) -> Option<&'static str> {
    use domain::error::ServiceErrorCategory;
    error.code().or(Some("BITLOCKER_RESTORE_FAILED"))
}

fn record_status(
    case_conn: &(impl CaseWriteAccess + ?Sized),
    data_source_id: &domain::DataSourceId,
    partition_index: u32,
    status: BitLockerRestoreStatus,
    error_code: Option<&str>,
) {
    if let Err(error) = BitLockerRestoreIntentRepo::new(case_conn).mark_status(
        data_source_id,
        partition_index,
        status,
        error_code,
    ) {
        tracing::warn!(
            data_source_id = data_source_id.0,
            partition_index,
            %error,
            "Failed to record BitLocker restore status"
        );
    }
}

#[cfg(test)]
#[path = "../../tests/unit/bitlocker_restore_on_open.rs"]
mod tests;
