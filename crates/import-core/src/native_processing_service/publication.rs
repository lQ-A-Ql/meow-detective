use domain::DataSourcePlatform;
use persistence_sqlite::repositories::{
    source_capability_repo::SourceCapabilityRepo, structure_receipt_repo::StructureReceiptRepo,
};
use persistence_sqlite::CaseWriteAccess;

use super::{NativeProcessingKind, NativeProcessingResult, ProcessingPublicationError};

pub fn publish_processing_capability(
    transaction: &(impl CaseWriteAccess + ?Sized),
    result: &NativeProcessingResult,
    receipt: &domain::structure::SnapshotAnalysisReceipt,
) -> Result<(), ProcessingPublicationError> {
    let confirmed = StructureReceiptRepo::new(transaction)
        .confirmed_snapshot(&result.source_revision.case_id, &receipt.id)?
        .ok_or(ProcessingPublicationError::Unconfirmed)?;
    let output = serde_json::to_value(result)?;
    let digest = infrastructure::hashing::sha256_bytes(&serde_json::to_vec(&output)?);
    if confirmed != *receipt
        || receipt.source_revision != result.source_revision
        || receipt.output_sha256 != digest
    {
        return Err(ProcessingPublicationError::ReceiptMismatch);
    }
    let capability = match result.kind {
        NativeProcessingKind::Graph => "graph",
        NativeProcessingKind::Search => "search",
        NativeProcessingKind::Platform => "platformFacts",
        NativeProcessingKind::Artifacts
        | NativeProcessingKind::Android
        | NativeProcessingKind::Plugins => "artifacts",
        NativeProcessingKind::Timeline => "timeline",
        NativeProcessingKind::Email => return Ok(()),
    };
    let progress_done = i64::try_from(result.counts.scanned_inputs).map_err(|_| {
        ProcessingPublicationError::CountOutOfRange {
            field: "scanned_inputs",
            value: result.counts.scanned_inputs,
        }
    })?;
    crate::import_pipeline::capability::mark_capability(
        transaction,
        &domain::CaseId(result.source_revision.case_id.clone()),
        &domain::DataSourceId(result.source_revision.source_id.clone()),
        capability,
        if result.kind == NativeProcessingKind::Platform
            && result.platform == DataSourcePlatform::Unknown
        {
            "notApplicable"
        } else if if matches!(
            result.kind,
            NativeProcessingKind::Artifacts | NativeProcessingKind::Plugins
        ) {
            result.artifacts_complete()
        } else {
            result.is_complete()
        } {
            "ready"
        } else {
            "partial"
        },
        None,
        Some(receipt),
    )?;
    let repository = SourceCapabilityRepo::new(transaction);
    let mut row = repository
        .get(
            &result.source_revision.case_id,
            &result.source_revision.source_id,
            capability,
        )?
        .expect("processing capability was published in the same transaction");
    row.phase = Some("done".into());
    row.progress_done = progress_done;
    row.progress_total = Some(row.progress_done);
    row.result_generation_name = Some(result.manifest.generation.clone());
    repository.upsert(&row)?;
    let revision = match result.kind {
        NativeProcessingKind::Artifacts
        | NativeProcessingKind::Android
        | NativeProcessingKind::Plugins => Some(result.manifest.artifact_revision),
        NativeProcessingKind::Timeline => Some(result.manifest.timeline_revision),
        _ => None,
    };
    if let Some(revision) = revision {
        repository.bind_record_revision(&row, revision)?;
    }
    Ok(())
}
