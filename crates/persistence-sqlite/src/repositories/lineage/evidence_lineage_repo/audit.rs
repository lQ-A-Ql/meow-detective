use rusqlite::Transaction;
use serde::Serialize;

use crate::repositories::audit_repo::{AuditAction, AuditRepo};

use super::{storage, LineageRepoError, LineageRepoResult};

pub(super) fn append<T: Serialize>(
    tx: &Transaction<'_>,
    case_id: &str,
    actor_id: &str,
    action: AuditAction,
    resource_id: &str,
    details: &T,
) -> LineageRepoResult<u64> {
    let details = storage::encode(details)?;
    if details.len() > 16384 {
        return Err(LineageRepoError::Limit("audit details"));
    }
    let entry = AuditRepo::<crate::ReadWrite>::from_conn(tx).log_with_ledger_in_transaction_raw(
        tx,
        Some(case_id),
        actor_id,
        &action,
        Some(resource_id),
        &details,
    )?;
    Ok(entry.sequence)
}
