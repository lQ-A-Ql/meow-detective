use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
};

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationResult,
};
use crate::structure_runtime::native_discovery::NativeObservationResult;

pub(super) fn prepare(
    result: &NativeObservationResult,
    prepared: &mut LineagePreparation,
) -> LineagePublicationResult<()> {
    let source = &result.capture.source;
    for observation in &result.observations {
        append(
            prepared,
            Fact {
                subject: EvidenceRef::source_revision(source.clone())?,
                predicate: "native-observation",
                native_identity: Some(observation.native_identity.clone()),
                scope: EvidenceScope::subject(),
                inputs: vec![],
                support_groups: vec![],
                native_versions: vec![observation.version.clone()],
                confidence: if observation.native_checksum_verified {
                    Confidence::Corroborated
                } else {
                    Confidence::Candidate
                },
                rule: "native-explicit-metadata-v1",
                relation: LineageRelationKind::Observation,
                verification: VerificationKind::NativeConsistency,
                coverage: None,
                payload: serde_json::to_value(observation)?,
                record: None,
            },
        )?;
    }
    Ok(())
}
