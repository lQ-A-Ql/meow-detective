use std::path::Path;

use domain::DataSourceId;
use persistence_source::analysis_results::{read_analysis_result_with_scope, AnalysisResultScope};
use persistence_sqlite::repositories::DataSourceRepo;

use crate::structure_runtime::{ActivityOutput, ActivityProof, NativeActivityResult};

use super::{
    LineageOrigin, LineagePublicationError, LineagePublicationResult, LineageVerification,
};

pub(super) fn verification(
    output: &ActivityOutput,
) -> LineagePublicationResult<LineageVerification> {
    use domain::evidence_lineage::{EvidenceScope, VerificationKind};
    let (kind, scope) = match output.proof.as_ref() {
        ActivityProof::Range(proof) => (
            evidence_lineage::range_verification(proof.receipt()),
            EvidenceScope::bytes(proof.receipt().ranges.clone())?,
        ),
        ActivityProof::Snapshot(_) => {
            (VerificationKind::MetadataAnalysis, EvidenceScope::subject())
        }
    };
    Ok(LineageVerification {
        kind,
        scope,
        coverage: None,
    })
}

pub(super) fn from_output(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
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
        native_kind: output.native.as_ref().map(|native| native.kind().into()),
        analysis_profile: output
            .analysis
            .as_ref()
            .map(|analysis| analysis.profile_id.clone()),
    })
}
