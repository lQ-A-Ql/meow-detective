use std::sync::atomic::AtomicBool;

use persistence_source::{
    analysis_results::AnalysisResult,
    fjall::{SourceReadSnapshot, SourceStore},
    runtime::ReadOnlySourceStorageHandle,
};
use persistence_sqlite::repositories::evidence_lineage_repo::{
    LineageRepoError, SnapshotExecutionEvidence,
};

use crate::analysis_service::{ensure_not_cancelled, AnalysisServiceError};

const PAGE_ROWS: usize = 512;
const PAGE_BYTES: u64 = 4 * 1024 * 1024;

pub(super) fn verified_snapshot(
    store: &SourceStore,
    native: &ReadOnlySourceStorageHandle,
    source_id: &str,
    confirmed: Option<&AnalysisResult>,
    cancel: &AtomicBool,
) -> Result<(SourceReadSnapshot, u64), AnalysisServiceError> {
    ensure_not_cancelled(cancel)?;
    let sequence = store
        .analysis_update_sequence()
        .map_err(super::native_output::clone_error)?;
    let fence = store
        .analysis_update_fence(sequence)
        .map_err(super::native_output::clone_error)?;
    let snapshot = store.database().read_snapshot();
    drop(fence);
    if let Some(confirmed) = confirmed {
        verify_records(native, &snapshot, source_id, confirmed, cancel)?;
    }
    ensure_not_cancelled(cancel)?;
    Ok((snapshot, sequence))
}

fn verify_records(
    native: &ReadOnlySourceStorageHandle,
    snapshot: &SourceReadSnapshot,
    source_id: &str,
    confirmed: &AnalysisResult,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    let mut verification = SnapshotExecutionEvidence::analysis(
        &confirmed.receipt,
        "native-processing",
        &confirmed.output,
    )
    .map_err(invalid_baseline)?;
    if !verification.requires_artifacts() || !verification.requires_timeline() {
        return Err(AnalysisServiceError::InvalidInput(
            "confirmed analysis baseline is missing its record sets".into(),
        ));
    }
    let _memory = source_kernel::resource_budget::current_pool()
        .acquire(
            source_kernel::resource_budget::Resources {
                bytes: PAGE_BYTES * 3,
                ..Default::default()
            },
            Some(cancel),
        )
        .map_err(|error| match error {
            source_kernel::resource_budget::ResourceError::Cancelled => {
                AnalysisServiceError::Cancelled
            }
            error => AnalysisServiceError::Io(error.into_io()),
        })?;
    verify_artifacts(native, snapshot, source_id, cancel, &mut verification)?;
    verify_timeline(native, snapshot, source_id, cancel, &mut verification)?;
    verification.finish().map_err(invalid_baseline)
}

fn verify_artifacts(
    native: &ReadOnlySourceStorageHandle,
    snapshot: &SourceReadSnapshot,
    source_id: &str,
    cancel: &AtomicBool,
    verification: &mut SnapshotExecutionEvidence,
) -> Result<(), AnalysisServiceError> {
    let mut cursor = None;
    loop {
        ensure_not_cancelled(cancel)?;
        let page = native
            .artifact_list_by_source_bounded(
                snapshot,
                source_id,
                cursor.as_deref(),
                PAGE_ROWS as u32,
                PAGE_BYTES,
            )
            .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
        verification.begin_membership_page();
        for record in page.records {
            ensure_not_cancelled(cancel)?;
            let payload = serde_json::to_value(record)
                .map_err(|error| AnalysisServiceError::InvalidInput(error.to_string()))?;
            verification
                .artifact_record(&payload)
                .map_err(invalid_baseline)?;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(());
        }
    }
}

fn verify_timeline(
    native: &ReadOnlySourceStorageHandle,
    snapshot: &SourceReadSnapshot,
    source_id: &str,
    cancel: &AtomicBool,
    verification: &mut SnapshotExecutionEvidence,
) -> Result<(), AnalysisServiceError> {
    let mut cursor = None;
    loop {
        ensure_not_cancelled(cancel)?;
        let page = native
            .timeline_scan_by_source_bounded(
                snapshot,
                source_id,
                cursor.as_deref(),
                PAGE_ROWS,
                PAGE_BYTES,
            )
            .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
        verification.begin_membership_page();
        for record in page.records {
            ensure_not_cancelled(cancel)?;
            let payload = serde_json::to_value(record)
                .map_err(|error| AnalysisServiceError::InvalidInput(error.to_string()))?;
            verification
                .timeline_record(&payload)
                .map_err(invalid_baseline)?;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(());
        }
    }
}

fn invalid_baseline(error: LineageRepoError) -> AnalysisServiceError {
    AnalysisServiceError::InvalidInput(format!("confirmed analysis baseline differs: {error}"))
}
