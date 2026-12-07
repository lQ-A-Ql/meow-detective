use domain::evidence_lineage::{
    AssertionIdentity, EvidenceAvailability, EvidenceRef, EvidenceScope, ExecutionEvidenceLink,
    LineageFact,
};

use crate::{
    proto::meow::{evidence::v1 as evidence, lineage::v1 as wire},
    CommandError,
};

pub(super) fn reference(value: &EvidenceRef) -> Result<evidence::EvidenceRef, CommandError> {
    crate::evidence_reference::to_proto(value)
        .map_err(|error| CommandError::internal(error.to_string()))
}

pub(super) fn identity(value: &AssertionIdentity) -> evidence::AssertionRef {
    evidence::AssertionRef {
        case_id: value.case_id().into(),
        logical_key: value.logical_key().into(),
        version_id: value.version_id().into(),
    }
}

pub(super) fn scope(value: &EvidenceScope) -> wire::Scope {
    wire::Scope {
        space: super::names::scope(value.kind()).into(),
        target_size: value.ranges().map(|ranges| ranges.target_size()),
        ranges: value
            .ranges()
            .map(|ranges| {
                ranges
                    .ranges()
                    .iter()
                    .map(|range| wire::Range {
                        start: range.start(),
                        length: range.length(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        name: value.name().map(str::to_owned),
        selector_sha256: value.selector_sha256().map(str::to_owned),
        relation_predicate: value.predicate().map(str::to_owned),
    }
}

pub(super) fn node(
    subject: &EvidenceRef,
    availability: &EvidenceAvailability,
) -> Result<wire::NodeSummary, CommandError> {
    Ok(wire::NodeSummary {
        reference: Some(reference(subject)?),
        availability: Some(wire::Availability {
            available: availability.is_available(),
            gaps: availability
                .gaps()
                .iter()
                .map(|gap| {
                    Ok(wire::Gap {
                        subject: Some(reference(gap.subject())?),
                        reason: super::names::unavailable(gap.reason()).into(),
                    })
                })
                .collect::<Result<_, CommandError>>()?,
        }),
    })
}

pub(super) fn fact(value: &LineageFact) -> Result<wire::FactSummary, CommandError> {
    Ok(wire::FactSummary {
        subject: Some(reference(&value.subject)?),
        predicate: value.predicate.clone(),
        confidence: super::names::confidence(value.confidence).into(),
        scope: Some(scope(&value.scope)),
        native_versions: value
            .native_versions
            .iter()
            .cloned()
            .map(crate::storage_range::native_version)
            .collect(),
        fixed_inputs: value
            .fixed_inputs
            .iter()
            .map(reference)
            .collect::<Result<_, _>>()?,
        support_groups: value
            .support_groups
            .iter()
            .map(super::support::definition)
            .collect::<Result<_, _>>()?,
        assessment_rule: value.assessment_rule.clone(),
        parser_id: value.parser_id.clone(),
        parser_version: value.parser_version.clone(),
        policy_version: value.policy_version.clone(),
    })
}

pub(super) fn execution(
    value: &ExecutionEvidenceLink,
) -> Result<wire::ExecutionSummary, CommandError> {
    let verification = value.verification();
    Ok(wire::ExecutionSummary {
        link_id: value.id().into(),
        subject: Some(reference(value.subject())?),
        run_id: value.run_id().into(),
        work_key: value.work_key().into(),
        attempt_id: value.attempt().attempt_id.clone(),
        owner: value.attempt().owner.clone(),
        receipt: Some(crate::receipt_reference::to_proto(verification.receipt())),
        verification_kind: super::names::verification(verification.kind()).into(),
        scope: Some(scope(verification.scope())),
        coverage: verification
            .coverage()
            .map(crate::structure_runs::coverage_message),
        coverage_complete: verification
            .coverage()
            .map(|coverage| {
                coverage
                    .is_complete()
                    .map_err(|error| CommandError::internal(error.to_string()))
            })
            .transpose()?,
    })
}
