use std::path::Path;

use domain::DataSourceId;
use persistence_source::analysis_results::{read_analysis_result_with_scope, AnalysisResultScope};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::repositories::evidence_lineage_repo::SnapshotExecutionEvidence;

use crate::structure_runtime::{ActivityOutput, ActivityProof, NativeActivityResult};

use super::{pages::LineageOrigin, LineagePublicationError, LineagePublicationResult};

pub(super) fn verification(
    output: &ActivityOutput,
) -> LineagePublicationResult<super::pages::LineageVerification> {
    use domain::evidence_lineage::{EvidenceScope, VerificationKind};
    let (kind, scope) = match output.proof.as_ref() {
        ActivityProof::Range(proof) => (
            super::range_trace::verification(proof.receipt()),
            EvidenceScope::bytes(proof.receipt().ranges.clone())?,
        ),
        ActivityProof::Snapshot(_) => {
            (VerificationKind::MetadataAnalysis, EvidenceScope::subject())
        }
    };
    Ok(super::pages::LineageVerification {
        kind,
        scope,
        coverage: None,
    })
}

pub(super) fn from_output(
    connection: &rusqlite::Connection,
    root: &Path,
    output: &ActivityOutput,
) -> LineagePublicationResult<LineageOrigin> {
    let kind = DataSourceRepo::new(connection).source_kind(&DataSourceId(
        output.proof.source_revision().source_id.clone(),
    ))?;
    let ActivityProof::Snapshot(proof) = output.proof.as_ref() else {
        return Ok(LineageOrigin::Range {
            scope: if matches!(
                kind,
                domain::DataSourceKind::Raw | domain::DataSourceKind::E01
            ) {
                AnalysisResultScope::VerifiedPhysical
            } else {
                AnalysisResultScope::PublishedGeneration
            },
        });
    };
    let scope = if matches!(output.native, Some(NativeActivityResult::Observation(_)))
        && matches!(
            kind,
            domain::DataSourceKind::Raw | domain::DataSourceKind::E01
        ) {
        AnalysisResultScope::VerifiedPhysical
    } else {
        AnalysisResultScope::PublishedGeneration
    };
    let stored = read_analysis_result_with_scope(
        root,
        &proof.receipt().source_revision,
        &proof.receipt().id,
        scope,
    )?;
    if stored.receipt != *proof.receipt() {
        return Err(LineagePublicationError::Binding);
    }
    Ok(LineageOrigin::Snapshot {
        reference: stored.reference,
        scope,
        native_kind: output
            .native
            .as_ref()
            .map(|native| super::native::payload(native).map(|(kind, _)| kind.into()))
            .transpose()?,
        analysis_profile: output
            .analysis
            .as_ref()
            .map(|analysis| analysis.profile_id.clone()),
    })
}

pub(super) fn restore(
    root: &Path,
    manifest: &super::LineageManifest,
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
    let stored = read_analysis_result_with_scope(
        root,
        manifest.binding.receipt.generation().source_revision(),
        manifest.binding.receipt.id(),
        *scope,
    )?;
    if stored.reference != *reference
        || domain::evidence_lineage::ReceiptRef::from_snapshot(&stored.receipt)?
            != manifest.binding.receipt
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
