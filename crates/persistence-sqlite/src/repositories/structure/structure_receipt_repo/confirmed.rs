use domain::structure::SnapshotAnalysisReceipt;
use rusqlite::params;

use super::{
    StoredStructureReceipt, StructureReceiptError, StructureReceiptRepo, StructureReceiptResult,
};

impl<M: crate::CaseAccessMode> StructureReceiptRepo<'_, M> {
    /// A superseded result is retained for audit, but cannot seed new output.
    pub fn is_superseded_result(
        &self,
        case_id: &str,
        receipt_id: &str,
    ) -> StructureReceiptResult<bool> {
        super::query::validate_lookup(case_id, receipt_id)?;
        Ok(self.conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM structure_receipt_runs AS receipt
                JOIN structure_superseded_result_attempts AS superseded
                    ON superseded.case_id=receipt.case_id AND superseded.run_id=receipt.run_id
                    AND superseded.attempt_id=receipt.attempt_id AND superseded.owner_id=receipt.owner_id
                WHERE receipt.case_id=?1 AND receipt.receipt_id=?2
            )",
            params![case_id, receipt_id],
            |row| row.get(0),
        )?)
    }

    pub fn confirmed_snapshot(
        &self,
        case_id: &str,
        receipt_id: &str,
    ) -> StructureReceiptResult<Option<SnapshotAnalysisReceipt>> {
        let Some(native) = self.get_native(case_id, receipt_id)? else {
            return Ok(None);
        };
        let StoredStructureReceipt::Snapshot(receipt) = native else {
            return Err(StructureReceiptError::Binding);
        };
        let confirmed: bool = self.conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM structure_receipt_runs AS receipt
                JOIN structure_run_activity_links AS link
                    ON link.case_id=receipt.case_id AND link.run_id=receipt.run_id
                    AND link.attempt_id=receipt.attempt_id
                JOIN structure_activities AS activity
                    ON activity.case_id=link.case_id AND activity.run_id=link.activity_run_id
                    AND activity.work_key=link.work_key
                WHERE receipt.case_id=?1 AND receipt.receipt_id=?2
                    AND activity.attempt_id=receipt.attempt_id
                    AND activity.owner_id=receipt.owner_id AND activity.state='succeeded'
                    AND activity.output_receipt=receipt.receipt_id
            )",
            params![case_id, receipt_id],
            |row| row.get(0),
        )?;
        Ok(confirmed.then_some(receipt))
    }

    pub fn latest_confirmed_snapshot_for_source_adapter(
        &self,
        source: &domain::structure::SourceRevisionRef,
        adapter_id: &str,
    ) -> StructureReceiptResult<Option<SnapshotAnalysisReceipt>> {
        use rusqlite::OptionalExtension;
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT body.receipt_json
                 FROM structure_receipt_runs AS receipt
                 JOIN structure_receipt_bodies AS body
                     ON body.case_id = receipt.case_id AND body.receipt_id = receipt.receipt_id
                 JOIN structure_run_activity_links AS link
                     ON link.case_id = receipt.case_id AND link.run_id = receipt.run_id
                     AND link.attempt_id = receipt.attempt_id
                 JOIN structure_activities AS activity
                     ON activity.case_id = link.case_id AND activity.run_id = link.activity_run_id
                     AND activity.work_key = link.work_key
                 JOIN structure_run_activity_definitions AS definition
                     ON definition.case_id = link.case_id AND definition.run_id = link.run_id
                     AND definition.work_key = link.work_key
                 WHERE receipt.case_id = ?1
                     AND receipt.source_id = ?2
                     AND receipt.source_revision = ?3
                     AND body.receipt_kind = 'snapshot'
                     AND activity.attempt_id = receipt.attempt_id
                     AND activity.owner_id = receipt.owner_id
                     AND activity.state = 'succeeded'
                     AND activity.output_receipt = receipt.receipt_id
                     AND json_extract(definition.definition_json, '$.work.adapterId') = ?4
                     AND NOT EXISTS (
                         SELECT 1 FROM structure_superseded_result_attempts AS superseded
                         WHERE superseded.case_id = receipt.case_id
                             AND superseded.run_id = receipt.run_id
                             AND superseded.attempt_id = receipt.attempt_id
                             AND superseded.owner_id = receipt.owner_id
                     )
                 ORDER BY receipt.sequence DESC
                 LIMIT 1",
                params![
                    source.case_id,
                    source.source_id,
                    source.revision,
                    adapter_id
                ],
                |row| row.get(0),
            )
            .optional()?;
        let Some(json) = json else {
            return Ok(None);
        };
        let StoredStructureReceipt::Snapshot(receipt) = StoredStructureReceipt::decode(&json)?
        else {
            return Err(StructureReceiptError::Binding);
        };
        if receipt.source_revision != *source {
            return Err(StructureReceiptError::Binding);
        }
        Ok(Some(receipt))
    }
}
