use domain::DataSourcePlatform;
use persistence_sqlite::repositories::{
    source_capability_repo::SourceCapabilityRepo, structure_receipt_repo::StructureReceiptRepo,
};
use rusqlite::Transaction;
use transport::CommandError;

use super::{NativeProcessingKind, NativeProcessingResult};

pub fn publish_processing_capability(
    transaction: &Transaction<'_>,
    result: &NativeProcessingResult,
    receipt: &domain::structure::SnapshotAnalysisReceipt,
) -> Result<(), CommandError> {
    let confirmed = StructureReceiptRepo::new(transaction)
        .confirmed_snapshot(&result.source_revision.case_id, &receipt.id)
        .map_err(CommandError::from_service_error)?
        .ok_or_else(|| CommandError::invalid_input("Analysis result is not confirmed"))?;
    let output = serde_json::to_value(result).map_err(CommandError::from_service_error)?;
    let digest = infrastructure::hashing::sha256_bytes(
        &serde_json::to_vec(&output).map_err(CommandError::from_service_error)?,
    );
    if confirmed != *receipt
        || receipt.source_revision != result.source_revision
        || receipt.output_sha256 != digest
    {
        return Err(CommandError::invalid_input(
            "Analysis result does not match its receipt",
        ));
    }
    let capability = match result.kind {
        NativeProcessingKind::Graph => "graph",
        NativeProcessingKind::Search => "search",
        NativeProcessingKind::Platform => "platformFacts",
        NativeProcessingKind::Artifacts | NativeProcessingKind::Android => "artifacts",
        NativeProcessingKind::Timeline => "timeline",
        NativeProcessingKind::Email => return Ok(()),
    };
    crate::import_pipeline::capability::mark_capability(
        transaction,
        &domain::CaseId(result.source_revision.case_id.clone()),
        &domain::DataSourceId(result.source_revision.source_id.clone()),
        capability,
        if result.kind == NativeProcessingKind::Platform
            && result.platform == DataSourcePlatform::Unknown
        {
            "notApplicable"
        } else if result.is_complete() {
            "ready"
        } else {
            "partial"
        },
        None,
        None,
        Some(receipt),
    )?;
    let repository = SourceCapabilityRepo::new(transaction);
    let mut row = repository
        .get(
            &result.source_revision.case_id,
            &result.source_revision.source_id,
            capability,
        )
        .map_err(CommandError::from_service_error)?
        .expect("processing capability was published in the same transaction");
    row.phase = Some("done".into());
    row.progress_done = i64::try_from(result.counts.scanned_inputs)
        .map_err(|_| CommandError::internal("Processing input count exceeds its storage range"))?;
    row.progress_total = Some(row.progress_done);
    row.result_generation_name = Some(result.manifest.generation.clone());
    repository
        .upsert(&row)
        .map_err(CommandError::from_service_error)?;
    let revision = match result.kind {
        NativeProcessingKind::Artifacts | NativeProcessingKind::Android => {
            Some(result.manifest.artifact_revision)
        }
        NativeProcessingKind::Timeline => Some(result.manifest.timeline_revision),
        _ => None,
    };
    if let Some(revision) = revision {
        repository
            .bind_record_revision(&row, revision)
            .map_err(CommandError::from_service_error)?;
    }
    Ok(())
}
