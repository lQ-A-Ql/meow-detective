use domain::{
    evidence_lineage::{AssertionSemanticVersion, EvidenceRef},
    structure::SnapshotAnalysisReceipt,
};
use rusqlite::params;

use super::{storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn analysis_output_assertion(
        &self,
        receipt: &SnapshotAnalysisReceipt,
    ) -> LineageRepoResult<Option<EvidenceRef>> {
        let confirmed =
            crate::repositories::structure_receipt_repo::StructureReceiptRepo::<M>::from_conn(
                self.conn,
            )
            .confirmed_snapshot(&receipt.source_revision.case_id, &receipt.id)?
            .ok_or(LineageRepoError::Binding("confirmed analysis input"))?;
        if confirmed != *receipt {
            return Err(LineageRepoError::Binding("analysis input receipt"));
        }
        let mut statement = self.conn.prepare(
            "SELECT DISTINCT version.version_json
             FROM lineage_generation_receipts AS receipt
             JOIN execution_evidence_links AS execution
                ON execution.case_id=receipt.case_id AND execution.receipt_key=receipt.receipt_key
             JOIN lineage_evidence_refs AS reference
                ON reference.case_id=execution.case_id AND reference.ref_id=execution.subject_ref_id
             JOIN provenance_assertion_versions AS version
                ON version.case_id=reference.case_id
                AND version.version_id=json_extract(reference.reference_json,'$.identity.versionId')
             WHERE receipt.case_id=?1 AND receipt.receipt_id=?2
                AND receipt.receipt_kind='snapshot_analysis'
                AND json_extract(version.version_json,'$.definition.predicate')='native-analysis-output'
                AND json_extract(version.version_json,'$.definition.parserId')='native-processing'
             LIMIT 2",
        )?;
        let mut rows = statement.query(params![receipt.source_revision.case_id, receipt.id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let version: AssertionSemanticVersion = storage::decode(&row.get::<_, String>(0)?)?;
        if rows.next()?.is_some()
            || version.definition().subject.source() != Some(&receipt.source_revision)
        {
            return Err(LineageRepoError::Binding(
                "analysis input semantic assertion",
            ));
        }
        Ok(Some(EvidenceRef::assertion(version.identity().clone())?))
    }
}
