use domain::evidence_lineage::{
    AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
    LineageRelationKind, SupportGroup, VerificationKind,
};
use domain::structure::{canonical_identity, NativeVersion, TargetCoverage};
use std::sync::Arc;

use super::{
    encoded_fact::EncodedLineageFact, pages::LineageBinding, preparation::LineagePreparation,
    LineagePublicationResult,
};

pub(super) struct Fact {
    pub subject: EvidenceRef,
    pub predicate: &'static str,
    pub native_identity: Option<String>,
    pub scope: EvidenceScope,
    pub inputs: Vec<EvidenceRef>,
    pub support_groups: Vec<SupportGroup>,
    pub native_versions: Vec<NativeVersion>,
    pub confidence: Confidence,
    pub rule: &'static str,
    pub relation: LineageRelationKind,
    pub verification: VerificationKind,
    pub coverage: Option<Arc<TargetCoverage>>,
    pub payload: serde_json::Value,
    pub record: Option<serde_json::Value>,
}

pub(super) fn append(
    prepared: &mut LineagePreparation,
    fact: Fact,
) -> LineagePublicationResult<()> {
    prepared.push_fact(prepare(prepared, fact)?)
}

pub(super) fn prepare(
    binding: &LineageBinding,
    fact: Fact,
) -> LineagePublicationResult<EncodedLineageFact> {
    let version = semantic_version(binding, &fact)?;
    EncodedLineageFact::encode(super::pages::PreparedFact {
        version,
        relation: fact.relation,
        verification: fact.verification,
        coverage: fact.coverage.map(Arc::unwrap_or_clone),
        record: fact.record,
    })
}

pub(super) fn semantic_version(
    binding: &LineageBinding,
    fact: &Fact,
) -> LineagePublicationResult<AssertionSemanticVersion> {
    Ok(AssertionSemanticVersion::new(AssertionDefinition {
        case_id: fact.subject.case_id().into(),
        logical_key: canonical_identity(
            "native-lineage-fact-v1",
            &(
                &fact.subject,
                fact.predicate,
                &fact.scope,
                &fact.native_identity,
            ),
        )?,
        subject: fact.subject.clone(),
        predicate: fact.predicate.into(),
        scope: fact.scope.clone(),
        native_versions: fact.native_versions.clone(),
        fixed_inputs: fact.inputs.clone(),
        support_groups: fact.support_groups.clone(),
        confidence: fact.confidence,
        assessment_rule: fact.rule.into(),
        parser_id: binding.parser_id.clone(),
        parser_version: binding.parser_version.clone(),
        policy_version: binding.policy_version.clone(),
        payload: fact.payload.clone(),
    })?)
}
