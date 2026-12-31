use crate::repositories::structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo};
use domain::evidence_lineage::{EvidenceRef, ReceiptRef};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use super::{
    receipt_validation, storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult,
};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    /// Resolves an existing published receipt; this method performs no evidence reads.
    pub fn record_receipt(&self, receipt: &ReceiptRef) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let inserted = self.record_receipt_in_transaction_raw(&tx, receipt)?;
        tx.commit()?;
        Ok(inserted)
    }

    pub fn record_receipt_in_transaction(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        receipt: &ReceiptRef,
    ) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        self.record_receipt_in_transaction_raw(tx.transaction(), receipt)
    }

    pub(crate) fn record_receipt_in_transaction_raw(
        &self,
        tx: &Transaction<'_>,
        receipt: &ReceiptRef,
    ) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(tx)?;
        storage::atomic(tx, || self.store_receipt(receipt))
    }

    pub fn receipt(
        &self,
        case_id: &str,
        receipt_key: &str,
    ) -> LineageRepoResult<Option<ReceiptRef>> {
        storage::text(case_id)?;
        storage::text(receipt_key)?;
        self.conn.query_row(
            "SELECT reference_json FROM lineage_generation_receipts WHERE case_id=?1 AND receipt_key=?2",
            params![case_id, receipt_key], |row| row.get::<_, String>(0),
        ).optional()?.map(|json| {
            let receipt:ReceiptRef=storage::decode(&json)?;
            let reference=EvidenceRef::receipt(receipt.clone())?;
            if receipt.generation().case_id()!=case_id || reference.canonical_id()?!=receipt_key {
                return Err(LineageRepoError::Conflict("receipt reference identity"));
            }
            Ok(receipt)
        }).transpose()
    }

    pub(super) fn store_receipt(&self, receipt: &ReceiptRef) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let evidence = EvidenceRef::receipt(receipt.clone())?;
        let key = evidence.canonical_id()?;
        if let Some(prior) = self.receipt(evidence.case_id(), &key)? {
            if prior != *receipt {
                return Err(LineageRepoError::Conflict("receipt reference"));
            }
            return Ok(false);
        }
        receipt_validation::resolve(self.conn, receipt)?;
        let prior_key: Option<String> = self
            .conn
            .query_row(
                "SELECT receipt_key FROM lineage_generation_receipts
             WHERE case_id=?1 AND receipt_kind=?2 AND receipt_id=?3",
                params![
                    evidence.case_id(),
                    storage::tag(&receipt.kind())?,
                    receipt.id()
                ],
                |row| row.get(0),
            )
            .optional()?;
        if prior_key.is_some() {
            return Err(LineageRepoError::Conflict("receipt generation"));
        }
        let source = receipt.generation().source_revision();
        self.conn.execute(
            "INSERT INTO lineage_generation_receipts(
                case_id,receipt_key,source_id,source_revision,generation,receipt_kind,
                receipt_id,reference_json
             ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                source.case_id,
                key,
                source.source_id,
                storage::number(source.revision)?,
                receipt.generation().generation(),
                storage::tag(&receipt.kind())?,
                receipt.id(),
                storage::encode(receipt)?,
            ],
        )?;
        Ok(true)
    }

    pub fn native_receipt(
        &self,
        receipt: &ReceiptRef,
    ) -> LineageRepoResult<StoredStructureReceipt> {
        storage::consistent_read(self.conn, || self.resolve_native_receipt(receipt))
    }

    fn resolve_native_receipt(
        &self,
        receipt: &ReceiptRef,
    ) -> LineageRepoResult<StoredStructureReceipt> {
        let key = EvidenceRef::receipt(receipt.clone())?.canonical_id()?;
        if self.receipt(receipt.generation().case_id(), &key)?.as_ref() != Some(receipt) {
            return Err(LineageRepoError::NotFound("native receipt reference"));
        }
        let native = StructureReceiptRepo::<M>::from_conn(self.conn)
            .get_native(receipt.generation().case_id(), receipt.id())?
            .ok_or(LineageRepoError::NotFound("native receipt body"))?;
        receipt_validation::require_structure_reference(receipt, &native)?;
        Ok(native)
    }
}
