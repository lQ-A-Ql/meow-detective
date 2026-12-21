use std::collections::BTreeSet;

use domain::{
    evidence_lineage::{EvidenceRef, ReceiptRef},
    report::ExportReportRequest,
};
use rusqlite::params;

use super::{
    EvidenceLineageRepo, LineageRepoError, LineageRepoResult, ReportSourceBinding, SourceState,
};
use crate::repositories::{
    storage_object_repo::StorageObjectRepo, structure_receipt_repo::StructureReceiptRepo,
};

pub(super) fn validate<M: crate::CaseWriteMode>(
    repository: &EvidenceLineageRepo<'_, M>,
    request: &ExportReportRequest,
    report_id: &str,
    binding: ReportSourceBinding,
    subjects: &mut BTreeSet<String>,
) -> LineageRepoResult<SourceState> {
    let subject = EvidenceRef::report(binding.generation.clone(), report_id)?;
    let source = binding.generation.source_revision();
    if source.case_id != request.case_id
        || binding.receipt.generation() != &binding.generation
        || binding.source_id != source.source_id
        || binding.generation_name != format!("analysis-results/{}", binding.receipt.id())
        || request
            .data_source_id
            .as_ref()
            .is_some_and(|id| *id != source.source_id)
        || !subjects.insert(subject.canonical_id()?)
    {
        return Err(LineageRepoError::Binding("report source binding"));
    }
    super::super::storage::digest(&binding.output_sha256)?;
    super::super::storage::digest(&binding.manifest_sha256)?;
    super::super::storage::text(&binding.artifact_generation)?;
    super::super::reference_validation::require_current(repository.conn, source)?;
    if let Some(proof) = &binding.archive {
        proof.require_registration(repository, &binding.receipt)?;
    }
    let receipt = StructureReceiptRepo::<M>::from_conn(repository.conn)
        .confirmed_snapshot(&request.case_id, binding.receipt.id())?
        .ok_or(LineageRepoError::Binding("confirmed report receipt"))?;
    if ReceiptRef::from_snapshot(&receipt)? != binding.receipt
        || receipt.output_sha256 != binding.output_sha256
    {
        return Err(LineageRepoError::Binding("confirmed report receipt"));
    }
    let assertion = repository
        .analysis_output_assertion(&receipt)?
        .ok_or(LineageRepoError::Binding("report analysis assertion"))?;
    if assertion.assertion_identity() != Some(&binding.analysis) {
        return Err(LineageRepoError::Binding("report analysis assertion"));
    }
    repository.require_reference(&assertion)?;
    if (binding.pages == 0) != binding.last_page.is_none()
        || (binding.pages == 0) != (binding.records == 0)
        || binding.records < binding.pages
    {
        return Err(LineageRepoError::Binding("report page totals"));
    }
    if let Some(last) = &binding.last_page {
        if last.case_id() != request.case_id
            || last.logical_key()
                != domain::report::lineage_logical_key(
                    &subject,
                    "report-input-page",
                    binding.pages - 1,
                )?
        {
            return Err(LineageRepoError::Binding("report final page identity"));
        }
    }
    if let Some(object) = &binding.object {
        let stored = StorageObjectRepo::<M>::from_conn(repository.conn)
            .version_by_id(&request.case_id, &object.id.0)?;
        if stored.as_ref() != Some(object) || object.derived_source_id != source.source_id {
            return Err(LineageRepoError::Binding("report object binding"));
        }
        let reference = EvidenceRef::object_version(&request.case_id, object.id.clone())?;
        repository.require_reference(&reference)?;
        if !repository.availability(&reference)?.is_available() {
            return Err(LineageRepoError::Binding("report object availability"));
        }
    }
    let existing: bool = repository.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM lineage_evidence_refs WHERE case_id=?1 AND ref_id=?2)",
        params![request.case_id, subject.canonical_id()?],
        |row| row.get(0),
    )?;
    if existing {
        return Err(LineageRepoError::Binding("existing report subject"));
    }
    Ok(SourceState {
        binding,
        subject,
        last_page: None,
        written_pages: 0,
        written_records: 0,
        last_artifact: None,
    })
}

pub(super) fn require_selection(
    sources: &[SourceState],
    request: &ExportReportRequest,
) -> LineageRepoResult<()> {
    if request.data_source_id.is_some() && sources.len() != 1 {
        return Err(LineageRepoError::Binding("report source selection"));
    }
    if !request.analysis_receipts.is_empty()
        && (request.analysis_receipts.len() != sources.len()
            || sources
                .iter()
                .any(|source| !request.analysis_receipts.contains(&source.binding.receipt)))
    {
        return Err(LineageRepoError::Binding("report receipt selection"));
    }
    Ok(())
}
