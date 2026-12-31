use rusqlite::{params, OptionalExtension};

use super::{
    StoredStructureReceipt, StructureReceiptError, StructureReceiptRepo, StructureReceiptResult,
};

impl<M: crate::CaseAccessMode> StructureReceiptRepo<'_, M> {
    pub(super) fn find_body(
        &self,
        case_id: &str,
        receipt_id: &str,
    ) -> StructureReceiptResult<Option<StoredStructureReceipt>> {
        let raw: Option<(String, u64, String, String, String, String)> = self
            .conn
            .prepare_cached(
                "SELECT source_id,source_revision,attempt_id,owner_id,receipt_kind,receipt_json
                 FROM structure_receipt_bodies WHERE case_id=?1 AND receipt_id=?2",
            )?
            .query_row(params![case_id, receipt_id], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .optional()?;
        raw.map(|(source_id, revision, attempt_id, owner_id, kind, json)| {
            let receipt = StoredStructureReceipt::decode(&json)?;
            let source = receipt.source_revision();
            if source.case_id != case_id
                || source.source_id != source_id
                || source.revision != revision
                || receipt.attempt().attempt_id != attempt_id
                || receipt.attempt().owner != owner_id
                || receipt.kind() != kind
                || receipt.id() != receipt_id
            {
                return Err(StructureReceiptError::Binding);
            }
            Ok(receipt)
        })
        .transpose()
    }

    pub(super) fn insert_body(
        &self,
        receipt: &StoredStructureReceipt,
        json: &str,
    ) -> StructureReceiptResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let source = receipt.source_revision();
        let attempt = receipt.attempt();
        self.conn.execute(
            "INSERT INTO structure_receipt_bodies(
                case_id,attempt_id,owner_id,source_id,source_revision,
                receipt_id,receipt_kind,receipt_json
             ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                source.case_id,
                attempt.attempt_id,
                attempt.owner,
                source.source_id,
                source.revision,
                receipt.id(),
                receipt.kind(),
                json,
            ],
        )?;
        Ok(())
    }
}
