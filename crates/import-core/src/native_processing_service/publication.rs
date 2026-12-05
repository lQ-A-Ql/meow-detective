use domain::DataSourcePlatform;
use persistence_sqlite::repositories::source_capability_repo::SourceCapabilityRepo;
use rusqlite::Transaction;
use transport::CommandError;

use super::{NativeProcessingKind, NativeProcessingResult};

pub fn publish_processing_capability(
    transaction: &Transaction<'_>,
    result: &NativeProcessingResult,
    receipt: Option<&domain::structure::SnapshotAnalysisReceipt>,
) -> Result<(), CommandError> {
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
        receipt,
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
    repository
        .upsert(&row)
        .map_err(CommandError::from_service_error)
}
