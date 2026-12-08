use std::collections::BTreeSet;

use domain::{
    evidence_lineage::{ReceiptKind, ReceiptRef},
    structure::SnapshotAnalysisReceipt,
};
use import_core::native_processing_service::{NativeProcessingKind, NativeProcessingResult};
use persistence_source::analysis_results::{read_analysis_result, AnalysisResultRef};
use persistence_sqlite::repositories::{
    evidence_lineage_repo::EvidenceLineageRepo,
    source_capability_repo::{SourceCapabilityRepo, SourceCapabilityRow},
    structure_receipt_repo::StructureReceiptRepo,
};

use super::{ReportError, ReportExportContext};

pub(super) struct SelectedAnalysis {
    pub reference: AnalysisResultRef,
    pub receipt: SnapshotAnalysisReceipt,
    pub processing: NativeProcessingResult,
}

pub(super) fn validate(
    context: &ReportExportContext<'_>,
    selected: BTreeSet<&str>,
) -> Result<(), ReportError> {
    let mut supplied = BTreeSet::new();
    for receipt in &context.request.analysis_receipts {
        receipt.validate()?;
        let source = receipt.generation().source_revision();
        if receipt.kind() != ReceiptKind::SnapshotAnalysis
            || source.case_id != context.case.id.0
            || !supplied.insert(source.source_id.as_str())
        {
            return Err(ReportError::InvalidInput("report analysis references"));
        }
    }
    if !supplied.is_empty() && supplied != selected {
        return Err(ReportError::InvalidInput(
            "report analysis source selection",
        ));
    }
    Ok(())
}

pub(super) fn resolve(
    context: &ReportExportContext<'_>,
    source_id: &str,
) -> Result<SelectedAnalysis, ReportError> {
    let explicit = context
        .request
        .analysis_receipts
        .iter()
        .find(|receipt| receipt.generation().source_revision().source_id == source_id);
    let row = if explicit.is_none() {
        let row = SourceCapabilityRepo::new(context.connection)
            .get(&context.case.id.0, source_id, "artifacts")?
            .ok_or(ReportError::AnalysisUnavailable)?;
        if row.derived != 0 || !matches!(row.state.as_str(), "ready" | "partial") {
            return Err(ReportError::AnalysisUnavailable);
        }
        Some(row)
    } else {
        None
    };
    let receipt_id = explicit
        .map(ReceiptRef::id)
        .or_else(|| {
            row.as_ref()
                .and_then(|row| row.result_receipt_id.as_deref())
        })
        .ok_or(ReportError::AnalysisUnavailable)?;
    let receipt = StructureReceiptRepo::new(context.connection)
        .confirmed_snapshot(&context.case.id.0, receipt_id)?
        .ok_or(ReportError::AnalysisUnavailable)?;
    let reference = ReceiptRef::from_snapshot(&receipt)?;
    if receipt.source_revision.source_id != source_id
        || explicit.is_some_and(|expected| *expected != reference)
    {
        return Err(ReportError::AnalysisChanged);
    }
    let native = EvidenceLineageRepo::new(context.connection).native_receipt(&reference)?;
    if native
        != persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt::Snapshot(
            receipt.clone(),
        )
    {
        return Err(ReportError::AnalysisChanged);
    }
    let stored = read_analysis_result(context.case_root, &receipt.source_revision, receipt_id)?;
    let processing: NativeProcessingResult = serde_json::from_value(stored.output)?;
    if stored.receipt != receipt || processing.source_revision != receipt.source_revision {
        return Err(ReportError::AnalysisChanged);
    }
    if !matches!(
        processing.kind,
        NativeProcessingKind::Artifacts
            | NativeProcessingKind::Email
            | NativeProcessingKind::Plugins
    ) {
        return Err(ReportError::Unsupported(
            "selected analysis does not publish report artifacts".into(),
        ));
    }
    if let Some(row) = &row {
        require_row(row, &receipt, &processing.manifest.generation)?;
    }
    Ok(SelectedAnalysis {
        reference: stored.reference,
        receipt,
        processing,
    })
}

fn require_row(
    row: &SourceCapabilityRow,
    receipt: &SnapshotAnalysisReceipt,
    generation: &str,
) -> Result<(), ReportError> {
    if !row.matches_receipt(receipt) || row.result_generation_name.as_deref() != Some(generation) {
        return Err(ReportError::AnalysisChanged);
    }
    Ok(())
}
