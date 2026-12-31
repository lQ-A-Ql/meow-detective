use domain::structure::{RunOwner, RunState};
use rusqlite::{params, Transaction, TransactionBehavior};
use serde::Serialize;
use serde_json::Value;

use super::{RunRepoError, RunRepoResult, StructureRunRepo};

pub const MAX_RECORD_BYTES: usize = 256 * 1024;
pub const MAX_REGISTRATION_BATCH: usize = 128;
pub const MAX_REGISTRATION_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_DEPENDENCIES: usize = 512;
pub const MAX_REGISTRATION_DEPENDENCIES: usize = 1024;
pub(super) const MAX_DEPENDENCY_CLOSURE: usize = 4096;

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub(super) fn require_transaction(&self) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        if self.conn.is_autocommit() {
            return Err(RunRepoError::Invalid(
                "write requires an existing transaction",
            ));
        }
        Ok(())
    }

    pub(super) fn write(&self) -> RunRepoResult<Transaction<'_>>
    where
        M: crate::CaseWriteMode,
    {
        if !self.conn.is_autocommit() {
            return Err(RunRepoError::Invalid(
                "write requires an immediate transaction boundary",
            ));
        }
        Ok(Transaction::new_unchecked(
            self.conn,
            TransactionBehavior::Immediate,
        )?)
    }

    pub(super) fn require_owner(&self, owner: &RunOwner, expected: RunState) -> RunRepoResult<()> {
        owner.validate()?;
        let matches: bool = self
            .conn
            .prepare_cached(
                "SELECT EXISTS (
                SELECT 1 FROM structure_runs AS run
                JOIN structure_run_attempts AS attempt ON attempt.case_id = run.case_id
                    AND attempt.run_id = run.run_id AND attempt.attempt_id = run.current_attempt_id
                WHERE run.case_id = ?1 AND run.run_id = ?2 AND run.current_attempt_id = ?3
                    AND run.owner_id = ?4 AND run.state = ?5
                    AND attempt.owner_id = ?4 AND attempt.state = ?5
             )",
            )?
            .query_row(
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id,
                    expected.as_str(),
                ],
                |row| row.get(0),
            )?;
        if !matches {
            return Err(RunRepoError::LostOwner);
        }
        Ok(())
    }
}

pub(super) fn label(value: &str) -> RunRepoResult<()> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(RunRepoError::Invalid("identity label"));
    }
    Ok(())
}

pub(super) fn encode<T: Serialize>(value: &T) -> RunRepoResult<String> {
    let json = serde_json::to_string(value)?;
    if json.len() > MAX_RECORD_BYTES {
        return Err(RunRepoError::Limit("record bytes"));
    }
    Ok(json)
}

pub(super) fn object(value: &Value) -> RunRepoResult<String> {
    if !value.is_object() {
        return Err(RunRepoError::Invalid("JSON envelope must be an object"));
    }
    encode(value)
}
