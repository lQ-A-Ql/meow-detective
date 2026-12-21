use std::{collections::HashMap, path::Path};

use domain::capability::{CapabilityKind, CapabilityState, SourceCapability};
use domain::evidence_lineage::ReceiptRef;
use persistence_source::runtime::{
    open_source_generation_read_only, ReadOnlySourceStorageHandle, StorageRuntimeError,
};
use persistence_sqlite::repositories::{
    SourceCapabilityRepo, SourceCapabilityRow, SourceRevisionRepo, StructureReceiptRepo,
};
use persistence_sqlite::{CaseReadAccess, DbError};

use super::CapabilityServiceError;

pub(super) enum ResultStatus {
    Current(ReceiptRef, String),
    Stale,
}

pub(super) fn apply(
    row: &mut SourceCapability,
    result: Option<ResultStatus>,
    publication_current: bool,
) {
    if !publication_current || matches!(result, Some(ResultStatus::Stale)) {
        row.state = CapabilityState::Stale;
        row.progress = None;
        row.detail = None;
        row.error_code = None;
    } else if let Some(ResultStatus::Current(receipt, digest)) = result {
        row.result_receipt = Some(receipt);
        row.result_sha256 = Some(digest);
    }
}

pub(super) fn confirmed(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    source_id: &str,
    rows: &HashMap<String, SourceCapabilityRow>,
) -> Result<HashMap<String, ResultStatus>, CapabilityServiceError> {
    if !rows.values().any(has_readable_receipt) {
        return Ok(HashMap::new());
    }
    let receipts = StructureReceiptRepo::new(connection);
    let revisions = SourceRevisionRepo::new(connection);
    let capabilities = SourceCapabilityRepo::new(connection);
    let mut results = HashMap::new();
    let mut generations = HashMap::new();
    for (kind, row) in rows {
        let Some(receipt_id) = row
            .result_receipt_id
            .as_ref()
            .filter(|_| has_readable_receipt(row))
        else {
            continue;
        };
        let receipt = receipts
            .confirmed_snapshot(&row.case_id, receipt_id)?
            .ok_or(persistence_sqlite::DbError::System(
                "capability analysis result is not confirmed".into(),
            ))?;
        let Some(generation) = row.result_generation_name.as_deref() else {
            return Err(
                DbError::System("capability analysis result has no generation".into()).into(),
            );
        };
        if !row.matches_receipt(&receipt) {
            return Err(persistence_sqlite::DbError::System(
                "capability analysis result does not match its receipt".into(),
            )
            .into());
        }
        let current_inputs = match revisions.dependency_revisions(&receipt.source_revision) {
            Ok(current) => current == receipt.dependency_revisions,
            Err(DbError::SourceRevisionChanged) => false,
            Err(error) => return Err(error.into()),
        };
        let current = if current_inputs
            && !receipts.is_superseded_result(&row.case_id, receipt_id)?
        {
            // A capability receipt pins a generation, not the latest source pointer.
            // Another capability can switch that pointer without replacing this result.
            let handle = match generations.entry(generation) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => entry.insert(
                    match open_source_generation_read_only(case_root, source_id, generation) {
                        Ok(handle) => Some(handle),
                        Err(
                            StorageRuntimeError::MissingRoot(_)
                            | StorageRuntimeError::InvalidRoot(_)
                            | StorageRuntimeError::SourceClosing(_),
                        ) => None,
                        Err(error) => return Err(DbError::System(error.to_string()).into()),
                    },
                ),
            };
            if let Some(handle) = handle {
                published_records_match(handle, kind, capabilities.published_record_revision(row)?)?
            } else {
                false
            }
        } else {
            false
        };
        results.insert(
            kind.clone(),
            if current {
                ResultStatus::Current(ReceiptRef::from_snapshot(&receipt)?, receipt.output_sha256)
            } else {
                ResultStatus::Stale
            },
        );
    }
    Ok(results)
}

fn published_records_match(
    handle: &ReadOnlySourceStorageHandle,
    kind: &str,
    expected: Option<u64>,
) -> Result<bool, DbError> {
    let snapshot = handle.snapshot();
    let revision = match CapabilityKind::from_storage_str(kind) {
        Ok(CapabilityKind::Artifacts) => handle.artifact_cursor_revision(&snapshot),
        Ok(CapabilityKind::Timeline) => handle.timeline_cursor_revision(&snapshot),
        _ => return Ok(true),
    }
    .map_err(|error| DbError::System(error.to_string()))?;
    Ok(expected == Some(revision))
}

fn has_readable_receipt(row: &SourceCapabilityRow) -> bool {
    row.result_receipt_id.is_some() && matches!(row.state.as_str(), "ready" | "partial")
}
