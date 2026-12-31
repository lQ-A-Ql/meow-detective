use domain::evidence_lineage::{
    Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, VerificationKind,
};
use serde::Deserialize;
use source_reconstruction::cluster_service::SourceTopologyFacts;

use super::{
    definition::{append, Fact},
    preparation::LineagePreparation,
    LineagePublicationError, LineagePublicationResult,
};

pub(super) fn prepare(
    result: &crate::structure_runtime::LayerAnalysisResult,
    prepared: &mut LineagePreparation,
) -> LineagePublicationResult<()> {
    let facts = SourceTopologyFacts::deserialize(&result.details)?;
    if facts.capture.source != result.source_revision {
        return Err(LineagePublicationError::Binding);
    }
    append(
        prepared,
        Fact {
            subject: EvidenceRef::source_revision(facts.capture.source.clone())?,
            predicate: "native-source-topology",
            native_identity: Some(facts.capture.source.source_id.clone()),
            scope: EvidenceScope::subject(),
            inputs: vec![],
            support_groups: vec![],
            native_versions: vec![],
            confidence: Confidence::Candidate,
            rule: "published-source-topology-v1",
            relation: LineageRelationKind::Observation,
            verification: VerificationKind::MetadataAnalysis,
            coverage: None,
            payload: result.details.clone(),
            record: None,
        },
    )?;
    for assertion in &facts.assertions {
        let inputs = facts
            .scope_file_basis
            .get(&assertion.subject_id)
            .into_iter()
            .flatten()
            .map(|file| EvidenceRef::file(prepared.receipt.generation().clone(), file.id.clone()))
            .collect::<Result<Vec<_>, _>>()?;
        append(
            prepared,
            Fact {
                subject: EvidenceRef::source_revision(facts.capture.source.clone())?,
                predicate: "native-topology-assertion",
                native_identity: Some(assertion.id.clone()),
                scope: EvidenceScope::subject(),
                inputs,
                support_groups: vec![],
                native_versions: vec![],
                confidence: Confidence::Candidate,
                rule: "native-topology-evidence-v1",
                relation: LineageRelationKind::Observation,
                verification: VerificationKind::MetadataAnalysis,
                coverage: None,
                payload: serde_json::to_value(assertion)?,
                record: None,
            },
        )?;
    }
    Ok(())
}
