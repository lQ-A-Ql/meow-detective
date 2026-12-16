use artifact_storage::{ArtifactStore, ObjectAddress};
use persistence_source::store::RecoveryState;
use persistence_sqlite::repositories::storage_control_repo::{
    StorageControlRepo, StorageOperationState,
};
use persistence_sqlite::repositories::storage_recovery_repo::StorageRecoveryStatusRecord;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession, CaseWriteTx};
use std::path::Path;
use thiserror::Error;
use uuid::Uuid;

mod operations;

#[derive(Debug, Error)]
pub enum StorageRecoveryError {
    #[error("storage recovery database operation failed: {0}")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("storage recovery operation failed: {0}")]
    Storage(#[from] persistence_source::store::StorageError),
    #[error("storage recovery source failed: {0}")]
    Source(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryDisposition {
    Ready,
    RecoveryRequired,
    RepairRequired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageRecoveryItem {
    pub operation_id: String,
    pub source_id: Option<String>,
    pub disposition: RecoveryDisposition,
    pub state: Option<RecoveryState>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageRecoveryReport {
    pub disposition: RecoveryDisposition,
    pub items: Vec<StorageRecoveryItem>,
}

pub fn scan_case(
    connection: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &str,
) -> Result<StorageRecoveryReport, StorageRecoveryError> {
    scan_case_with_artifacts(connection, case_root, case_id, true)
}

pub fn scan_case_preflight(
    connection: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &str,
) -> Result<StorageRecoveryReport, StorageRecoveryError> {
    scan_case_with_artifacts(connection, case_root, case_id, false)
}

fn scan_case_with_artifacts(
    connection: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &str,
    verify_object_content: bool,
) -> Result<StorageRecoveryReport, StorageRecoveryError> {
    let operations = StorageControlRepo::new(connection).list_open_operations(case_id)?;
    let mut items = Vec::with_capacity(operations.len() + 1);
    verify_manifests(connection, case_root, case_id, &mut items)?;
    verify_artifacts(
        connection,
        case_root,
        case_id,
        verify_object_content,
        &mut items,
    )?;
    items.extend(operations::scan_open_operations(
        connection, case_root, operations,
    )?);
    let disposition = items
        .iter()
        .fold(RecoveryDisposition::Ready, |current, item| {
            match (current, item.disposition) {
                (_, RecoveryDisposition::RepairRequired)
                | (RecoveryDisposition::RepairRequired, _) => RecoveryDisposition::RepairRequired,
                (_, RecoveryDisposition::RecoveryRequired)
                | (RecoveryDisposition::RecoveryRequired, _) => {
                    RecoveryDisposition::RecoveryRequired
                }
                _ => RecoveryDisposition::Ready,
            }
        });
    let report = StorageRecoveryReport { disposition, items };
    persist_recovery_status(connection, case_id, &report)?;
    Ok(report)
}

fn persist_recovery_status(
    connection: &mut CaseWriteSession,
    case_id: &str,
    report: &StorageRecoveryReport,
) -> Result<(), StorageRecoveryError> {
    connection.with_immediate_tx(|transaction| {
        persist_recovery_status_in_transaction(transaction, case_id, report)
    })
}

fn persist_recovery_status_in_transaction(
    connection: &CaseWriteTx<'_>,
    case_id: &str,
    report: &StorageRecoveryReport,
) -> Result<(), StorageRecoveryError> {
    let repo = StorageControlRepo::new(connection);
    let now = chrono::Utc::now().to_rfc3339();
    repo.clear_recovery_status(case_id)?;
    let mut rows = report
        .items
        .iter()
        .map(|item| {
            let operation_id = repo
                .find_operation(&item.operation_id)?
                .map(|operation| operation.operation_id);
            Ok(StorageRecoveryStatusRecord {
                case_id: case_id.to_owned(),
                scope_key: recovery_scope_key(item),
                source_id: item.source_id.clone(),
                operation_id,
                disposition: disposition_name(item.disposition).to_owned(),
                storage_state: item
                    .state
                    .map(|state| format!("{state:?}").to_ascii_lowercase()),
                detail: item.detail.clone(),
                scanned_at: now.clone(),
            })
        })
        .collect::<Result<Vec<_>, persistence_sqlite::DbError>>()?;
    if rows.is_empty() {
        rows.push(StorageRecoveryStatusRecord {
            case_id: case_id.to_owned(),
            scope_key: "case".to_owned(),
            source_id: None,
            operation_id: None,
            disposition: disposition_name(report.disposition).to_owned(),
            storage_state: None,
            detail: "case storage recovery scan completed".to_owned(),
            scanned_at: now,
        });
    }
    for row in rows {
        repo.upsert_recovery_status(&row)?;
    }
    Ok(())
}

fn recovery_scope_key(item: &StorageRecoveryItem) -> String {
    item.source_id
        .as_ref()
        .map(|source_id| format!("source:{source_id}:{}", item.operation_id))
        .unwrap_or_else(|| item.operation_id.clone())
}

fn disposition_name(disposition: RecoveryDisposition) -> &'static str {
    match disposition {
        RecoveryDisposition::Ready => "ready",
        RecoveryDisposition::RecoveryRequired => "recovery_required",
        RecoveryDisposition::RepairRequired => "repair_required",
    }
}

fn verify_manifests(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
    items: &mut Vec<StorageRecoveryItem>,
) -> Result<(), StorageRecoveryError> {
    for manifest in StorageControlRepo::new(connection).list_manifests(case_id)? {
        let path = case_root.join(&manifest.relative_path);
        if !path.is_dir() {
            items.push(StorageRecoveryItem {
                operation_id: format!("manifest:{}", manifest.manifest_id),
                source_id: manifest.source_id,
                disposition: RecoveryDisposition::RepairRequired,
                state: None,
                detail: "registered storage manifest path is missing".to_owned(),
            });
        }
    }
    Ok(())
}

pub fn repair_operation(
    connection: &mut CaseWriteSession,
    case_id: &str,
    operation_id: &str,
    reason: &str,
) -> Result<(), StorageRecoveryError> {
    connection.with_immediate_tx(|transaction| {
        repair_operation_in_transaction(transaction, case_id, operation_id, reason)
    })
}

fn repair_operation_in_transaction(
    connection: &CaseWriteTx<'_>,
    case_id: &str,
    operation_id: &str,
    reason: &str,
) -> Result<(), StorageRecoveryError> {
    let repo = StorageControlRepo::new(connection);
    let operation = repo.find_operation(operation_id)?.ok_or_else(|| {
        StorageRecoveryError::Source("storage operation was not found".to_owned())
    })?;
    if operation.case_id != case_id {
        return Err(StorageRecoveryError::Source(
            "storage operation belongs to another case".to_owned(),
        ));
    }
    repo.update_operation_state(
        operation_id,
        StorageOperationState::Failed,
        &chrono::Utc::now().to_rfc3339(),
        Some(reason),
    )?;
    repo.insert_repair_event(
        &persistence_sqlite::repositories::storage_control_repo::StorageRepairEventRecord {
            event_id: Uuid::new_v4().to_string(),
            case_id: operation.case_id,
            source_id: operation.source_id,
            operation_id: Some(operation_id.to_owned()),
            event_kind: "storage_operation_repair".to_owned(),
            state: "failed".to_owned(),
            details_json: Some(serde_json::json!({"reason": reason}).to_string()),
            error_code: Some(reason.to_owned()),
        },
    )?;
    Ok(())
}

fn verify_artifacts(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
    verify_content: bool,
    items: &mut Vec<StorageRecoveryItem>,
) -> Result<(), StorageRecoveryError> {
    let store = ArtifactStore::from_objects_root(case_root.join("artifacts").join("objects"))
        .map_err(|error| StorageRecoveryError::Source(error.to_string()))?;
    let started = std::time::Instant::now();
    let objects = StorageControlRepo::new(connection).list_ready_artifacts(case_id)?;
    let mut total_bytes = 0u64;
    for object in &objects {
        let address = ObjectAddress::parse(&object.sha256)
            .map_err(|error| StorageRecoveryError::Source(error.to_string()))?;
        let checked = std::fs::symlink_metadata(store.object_path(&address))
            .map_err(|error| error.to_string())
            .and_then(|metadata| {
                if !metadata.is_file()
                    || metadata.file_type().is_symlink()
                    || u64::try_from(object.stored_length).ok() != Some(metadata.len())
                {
                    return Err(
                        "artifact object metadata does not match its publication".to_owned()
                    );
                }
                total_bytes = total_bytes.saturating_add(metadata.len());
                if verify_content {
                    store.verify(&address).map_err(|error| error.to_string())?;
                }
                Ok(())
            });
        if let Err(error) = checked {
            items.push(StorageRecoveryItem {
                operation_id: format!("artifact:{}", object.object_id),
                source_id: None,
                disposition: RecoveryDisposition::RepairRequired,
                state: None,
                detail: format!("artifact object verification failed: {error}"),
            });
        }
    }
    tracing::info!(
        objects = objects.len(),
        total_object_bytes = total_bytes,
        verify_content,
        elapsed_ms = started.elapsed().as_millis(),
        "Artifact integrity scan completed"
    );
    Ok(())
}
