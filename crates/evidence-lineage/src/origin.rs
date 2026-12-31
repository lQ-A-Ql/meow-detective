use std::path::Path;

use persistence_source::analysis_results::read_analysis_result_with_scope;
use persistence_sqlite::repositories::SnapshotExecutionEvidence;

use super::{LineageManifest, LineageOrigin, LineagePublicationError, LineagePublicationResult};

pub(super) fn restore(
    root: &Path,
    manifest: &LineageManifest,
) -> LineagePublicationResult<Option<SnapshotExecutionEvidence>> {
    let LineageOrigin::Snapshot {
        reference,
        scope,
        native_kind,
        analysis_profile,
    } = &manifest.origin
    else {
        return Ok(None);
    };
    let receipt = &manifest.binding.receipt;
    let stored = read_analysis_result_with_scope(
        root,
        receipt.generation().source_revision(),
        receipt.id(),
        *scope,
    )?;
    if stored.reference != *reference
        || domain::evidence_lineage::ReceiptRef::from_snapshot(&stored.receipt)? != *receipt
    {
        return Err(LineagePublicationError::Binding);
    }
    match (native_kind, analysis_profile) {
        (Some(kind), None) => Ok(Some(SnapshotExecutionEvidence::native(
            &stored.receipt,
            kind,
            &stored.output,
        )?)),
        (None, Some(profile)) => Ok(Some(SnapshotExecutionEvidence::analysis(
            &stored.receipt,
            profile,
            &stored.output,
        )?)),
        _ => Err(LineagePublicationError::Binding),
    }
}
