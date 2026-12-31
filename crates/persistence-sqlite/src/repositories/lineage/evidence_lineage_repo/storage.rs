use rusqlite::{Connection, Transaction};
use serde::{de::DeserializeOwned, Serialize};

use super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult, MAX_LINEAGE_RECORD_BYTES};

pub(super) fn text(value: &str) -> LineageRepoResult<()> {
    if value.is_empty()
        || value.len() > 4096
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return Err(LineageRepoError::Invalid("identity text"));
    }
    Ok(())
}

pub(super) fn digest(value: &str) -> LineageRepoResult<()> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(LineageRepoError::Invalid("SHA-256"));
    }
    Ok(())
}

pub(super) fn encode<T: Serialize>(value: &T) -> LineageRepoResult<String> {
    let json = serde_json::to_string(value)?;
    if json.len() > MAX_LINEAGE_RECORD_BYTES {
        return Err(LineageRepoError::Limit("record bytes"));
    }
    Ok(json)
}

pub(super) fn decode<T: DeserializeOwned>(json: &str) -> LineageRepoResult<T> {
    if json.len() > MAX_LINEAGE_RECORD_BYTES {
        return Err(LineageRepoError::Limit("stored record bytes"));
    }
    Ok(serde_json::from_str(json)?)
}

pub(super) fn tag<T: Serialize>(value: &T) -> LineageRepoResult<String> {
    serde_json::to_value(value)?
        .as_str()
        .map(str::to_owned)
        .ok_or(LineageRepoError::Invalid("enum tag"))
}

pub(super) fn decode_tag<T: DeserializeOwned>(value: &str) -> LineageRepoResult<T> {
    Ok(serde_json::from_value(serde_json::Value::String(
        value.into(),
    ))?)
}

pub(super) fn consistent_read<T>(
    conn: &Connection,
    operation: impl FnOnce() -> LineageRepoResult<T>,
) -> LineageRepoResult<T> {
    let tx = conn
        .is_autocommit()
        .then(|| conn.unchecked_transaction())
        .transpose()?;
    let value = operation()?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(value)
}

pub(super) fn number(value: u64) -> LineageRepoResult<i64> {
    i64::try_from(value).map_err(|_| LineageRepoError::Limit("SQLite integer"))
}

pub(super) fn require_case(conn: &Connection, case_id: &str) -> LineageRepoResult<()> {
    text(case_id)?;
    let exists: bool = conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM cases WHERE id=?1)")?
        .query_row([case_id], |row| row.get(0))?;
    if !exists {
        return Err(LineageRepoError::NotFound("case"));
    }
    Ok(())
}

pub(super) fn atomic<T>(
    tx: &Transaction<'_>,
    operation: impl FnOnce() -> LineageRepoResult<T>,
) -> LineageRepoResult<T> {
    tx.execute_batch("SAVEPOINT evidence_lineage_write")?;
    match operation() {
        Ok(value) => {
            tx.execute_batch("RELEASE evidence_lineage_write")?;
            Ok(value)
        }
        Err(error) => {
            tx.execute_batch("ROLLBACK TO evidence_lineage_write; RELEASE evidence_lineage_write")?;
            Err(error)
        }
    }
}

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub(super) fn require_transaction(&self, tx: &Transaction<'_>) -> LineageRepoResult<()> {
        if self.conn.is_autocommit() || !std::ptr::eq(self.conn, &**tx) {
            return Err(LineageRepoError::Invalid("transaction connection"));
        }
        Ok(())
    }
}
