use rusqlite::{params, Transaction, TransactionBehavior};

use super::{
    StoredStructureReceipt, StructureReceiptError, StructureReceiptRepo, StructureReceiptResult,
    StructureReceiptScope,
};

impl<M: crate::CaseAccessMode> StructureReceiptRepo<'_, M> {
    /// Returns whether a new run binding to the immutable native body was recorded.
    pub fn insert(
        &self,
        scope: &StructureReceiptScope,
        receipt: &StoredStructureReceipt,
    ) -> StructureReceiptResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        if !self.conn.is_autocommit() {
            return Err(StructureReceiptError::Invalid(
                "insert requires its own transaction",
            ));
        }
        let transaction = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let inserted = self.insert_in_transaction(scope, receipt)?;
        transaction.commit()?;
        Ok(inserted)
    }

    /// The caller commits the receipt, successful activity and event in the same transaction.
    /// The live verified proof and its publication fence remain the caller's responsibility.
    pub fn insert_in_transaction(
        &self,
        scope: &StructureReceiptScope,
        receipt: &StoredStructureReceipt,
    ) -> StructureReceiptResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        if self.conn.is_autocommit() {
            return Err(StructureReceiptError::Invalid(
                "an existing write transaction is required",
            ));
        }
        scope.require_receipt(receipt)?;
        let json = receipt.encode()?;
        let stored = self.find_body(&scope.owner.key.case_id, receipt.id())?;
        if stored.as_ref().is_some_and(|stored| stored != receipt) {
            return Err(StructureReceiptError::Conflict);
        }
        if self.has_run_binding(scope, receipt.id())? {
            return Ok(false);
        }
        self.require_active_owner(scope)?;
        self.require_current_dependencies(receipt)?;
        if stored.is_none() {
            self.insert_body(receipt, &json)?;
        }
        self.conn.execute(
            "INSERT INTO structure_receipt_runs(
                case_id,run_id,attempt_id,owner_id,source_id,source_revision,
                receipt_id
             ) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![
                scope.owner.key.case_id,
                scope.owner.key.run_id,
                scope.owner.attempt_id,
                scope.owner.owner_id,
                scope.source_revision.source_id,
                scope.source_revision.revision,
                receipt.id(),
            ],
        )?;
        Ok(true)
    }

    fn has_run_binding(
        &self,
        scope: &StructureReceiptScope,
        receipt_id: &str,
    ) -> StructureReceiptResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM structure_receipt_runs
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4
                    AND source_id=?5 AND source_revision=?6 AND receipt_id=?7
             )",
            params![
                scope.owner.key.case_id,
                scope.owner.key.run_id,
                scope.owner.attempt_id,
                scope.owner.owner_id,
                scope.source_revision.source_id,
                scope.source_revision.revision,
                receipt_id,
            ],
            |row| row.get(0),
        )?)
    }
}
