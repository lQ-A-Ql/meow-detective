use domain::structure::{RunOwner, SourceRevisionRef};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{
    StoredStructureReceipt, StructureReceiptError, StructureReceiptRepo, StructureReceiptResult,
};
use crate::repositories::source_revision_repo::SourceRevisionRepo;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureReceiptScope {
    pub owner: RunOwner,
    pub source_revision: SourceRevisionRef,
}

impl StructureReceiptScope {
    pub fn validate(&self) -> StructureReceiptResult<()> {
        self.owner
            .validate()
            .map_err(|_| StructureReceiptError::Binding)?;
        if self.source_revision.case_id != self.owner.key.case_id
            || self.source_revision.source_id.trim().is_empty()
            || self.source_revision.source_id.len() > 512
            || self.source_revision.source_id.chars().any(char::is_control)
            || self.source_revision.revision == 0
            || self.source_revision.revision > i64::MAX as u64
        {
            return Err(StructureReceiptError::Binding);
        }
        Ok(())
    }

    pub(super) fn require_receipt(
        &self,
        receipt: &StoredStructureReceipt,
    ) -> StructureReceiptResult<()> {
        self.validate()?;
        if receipt.source_revision() != &self.source_revision
            || receipt.attempt().attempt_id != self.owner.attempt_id
            || receipt.attempt().owner != self.owner.owner_id
        {
            return Err(StructureReceiptError::Binding);
        }
        Ok(())
    }
}

impl<M: crate::CaseAccessMode> StructureReceiptRepo<'_, M> {
    pub(super) fn require_active_owner(
        &self,
        scope: &StructureReceiptScope,
    ) -> StructureReceiptResult<()> {
        let owner = &scope.owner;
        let active: bool = self.conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM structure_runs AS run
                JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
                    AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
                WHERE run.case_id=?1 AND run.run_id=?2 AND run.current_attempt_id=?3
                    AND run.owner_id=?4 AND run.state='running'
                    AND attempt.owner_id=?4 AND attempt.state='running'
            )",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id
            ],
            |row| row.get(0),
        )?;
        if !active {
            return Err(StructureReceiptError::LostOwner);
        }
        Ok(())
    }

    pub(super) fn require_current_dependencies(
        &self,
        receipt: &StoredStructureReceipt,
    ) -> StructureReceiptResult<()> {
        let current = SourceRevisionRepo::<M>::from_conn(self.conn)
            .dependency_revisions(receipt.source_revision())
            .map_err(StructureReceiptError::Database)?;
        if current != receipt.dependency_revisions() {
            return Err(StructureReceiptError::StaleDependencies);
        }
        Ok(())
    }
}
