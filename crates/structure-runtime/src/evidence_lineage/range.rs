use std::sync::Arc;

use domain::evidence_lineage::{Confidence, EvidenceRef, EvidenceScope, LineageRelationKind};
use domain::structure::{ByteCoverage, ReadVerification, TargetCoverage, VerificationReceipt};

use crate::structure_runtime::ActivityDefinition;

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationError, LineagePublicationResult,
};

pub(super) fn prepare(
    activity: &ActivityDefinition,
    receipt: &VerificationReceipt,
    prepared: &mut LineagePreparation,
) -> LineagePublicationResult<()> {
    let target = activity
        .subject
        .target()
        .ok_or(LineagePublicationError::Binding)?;
    let generation = prepared.receipt.generation().clone();
    let inputs = receipt
        .dependency_revisions
        .iter()
        .cloned()
        .map(EvidenceRef::source_revision)
        .collect::<Result<Vec<_>, _>>()?;
    let coverage = (receipt.verification == ReadVerification::RangeCoverage).then(|| {
        Arc::new(TargetCoverage::Bytes(ByteCoverage {
            target_size: receipt.ranges.target_size(),
            requested: receipt.ranges.ranges().to_vec(),
            verified: receipt.ranges.ranges().to_vec(),
            native_holes: vec![],
            unknown: vec![],
            unreadable: vec![],
        }))
    });
    append(
        prepared,
        Fact {
            subject: EvidenceRef::target(
                generation,
                target
                    .identity()
                    .map_err(|_| LineagePublicationError::Binding)?,
            )?,
            predicate: "verified-range",
            native_identity: None,
            scope: EvidenceScope::bytes(receipt.ranges.clone())?,
            inputs,
            support_groups: vec![],
            native_versions: vec![],
            confidence: Confidence::Corroborated,
            rule: "native-range-verification-v1",
            relation: LineageRelationKind::Observation,
            verification: super::range_trace::verification(receipt),
            coverage,
            payload: serde_json::json!({"target":target,"ranges":receipt.ranges,
            "outputSha256":receipt.output_sha256,"verification":receipt.verification}),
            record: None,
        },
    )
}
