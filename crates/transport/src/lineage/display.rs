use super::{name, number};
use crate::{dto::evidence_lineage as model, proto::meow::lineage::v1 as wire, CommandError};

fn reference(
    value: model::EvidenceLineageReferenceDto,
) -> Result<wire::ReferenceSummary, CommandError> {
    Ok(wire::ReferenceSummary {
        reference_json: value.reference_json,
        kind: name(value.kind)?,
        case_id: value.case_id,
        source_id: value.source_id,
        revision: value.revision.map(number).transpose()?,
        generation: value.generation,
        local_id: value.local_id,
        observation_id: value.observation_id,
        object_version_id: value.object_version_id,
        assertion_version_id: value.assertion_version_id,
        receipt_id: value.receipt_id,
    })
}

fn scope(value: model::EvidenceLineageScopeDto) -> Result<wire::Scope, CommandError> {
    Ok(wire::Scope {
        space: name(value.space)?,
        target_size: value.target_size.map(number).transpose()?,
        ranges: value
            .ranges
            .into_iter()
            .map(|value| {
                Ok(wire::Range {
                    start: number(value.start)?,
                    length: number(value.length)?,
                })
            })
            .collect::<Result<_, CommandError>>()?,
        name: value.name,
        selector_sha256: value.selector_sha256,
    })
}

pub(super) fn node(
    value: model::EvidenceLineageNodeSummaryDto,
) -> Result<wire::NodeSummary, CommandError> {
    let availability = match value.availability {
        model::EvidenceLineageAvailabilityDto::Available => wire::Availability {
            available: true,
            gaps: Vec::new(),
        },
        model::EvidenceLineageAvailabilityDto::Unavailable { gaps } => wire::Availability {
            available: false,
            gaps: gaps
                .into_iter()
                .map(|gap| {
                    Ok(wire::Gap {
                        subject: Some(reference(gap.subject)?),
                        reason: name(gap.reason)?,
                    })
                })
                .collect::<Result<_, CommandError>>()?,
        },
    };
    Ok(wire::NodeSummary {
        reference: Some(reference(value.reference)?),
        availability: Some(availability),
    })
}

pub(super) fn fact(
    value: model::EvidenceLineageFactSummaryDto,
) -> Result<wire::FactSummary, CommandError> {
    Ok(wire::FactSummary {
        subject: Some(reference(value.subject)?),
        predicate: value.predicate,
        confidence: name(value.confidence)?,
        scope: Some(scope(value.scope)?),
        native_versions: value.native_versions,
        assessment_rule: value.assessment_rule,
        parser_id: value.parser_id,
        parser_version: value.parser_version,
        policy_version: value.policy_version,
    })
}

pub(super) fn support(
    value: model::EvidenceLineageSupportSummaryDto,
) -> Result<wire::SupportSummary, CommandError> {
    Ok(wire::SupportSummary {
        link_id: value.link_id,
        assertion_version_id: value.assertion_version_id,
        relation: name(value.relation)?,
        subject: Some(reference(value.subject)?),
        input: Some(reference(value.input)?),
        required: value.required,
        group: value.group.map(group).transpose()?,
        member: value
            .member
            .map(|value| {
                Ok::<wire::SupportMember, CommandError>(wire::SupportMember {
                    role: value.role,
                    scope: Some(scope(value.scope)?),
                    slot: value.slot,
                })
            })
            .transpose()?,
    })
}

fn group(value: model::EvidenceLineageSupportGroupDto) -> Result<wire::SupportGroup, CommandError> {
    use wire::support_semantics::Semantics;
    Ok(wire::SupportGroup {
        group_id: value.group_id,
        scope: Some(scope(value.scope)?),
        member_count: number(value.member_count)?,
        semantics: Some(wire::SupportSemantics {
            semantics: Some(match value.semantics {
                model::EvidenceLineageSupportSemanticsDto::AllRequired => {
                    Semantics::AllRequired(true)
                }
                model::EvidenceLineageSupportSemanticsDto::SelectedReplica {
                    selected,
                    selection_witness_sha256,
                } => Semantics::SelectedReplica(wire::SelectedReplica {
                    selected: Some(reference(selected)?),
                    selection_witness_sha256,
                }),
                model::EvidenceLineageSupportSemanticsDto::NativeRecovery {
                    algorithm_id,
                    algorithm_version,
                    parameters_sha256,
                    version_witness_sha256,
                    version_conditions,
                } => Semantics::NativeRecovery(wire::NativeRecovery {
                    algorithm_id,
                    algorithm_version,
                    parameters_sha256,
                    version_witness_sha256,
                    version_conditions,
                }),
            }),
        }),
    })
}

pub(super) fn execution(
    value: model::EvidenceLineageExecutionSummaryDto,
) -> Result<wire::ExecutionSummary, CommandError> {
    let complete = value
        .coverage
        .as_ref()
        .map(|value| {
            value
                .is_complete()
                .map_err(|error| CommandError::internal(error.to_string()))
        })
        .transpose()?;
    Ok(wire::ExecutionSummary {
        link_id: value.link_id,
        subject: Some(reference(value.subject)?),
        run_id: value.run_id,
        work_key: value.work_key,
        attempt_id: value.attempt_id,
        receipt_id: value.receipt_id,
        verification_kind: name(value.verification_kind)?,
        scope: Some(scope(value.scope)?),
        coverage: value
            .coverage
            .as_ref()
            .map(crate::structure_runs::coverage_message),
        coverage_complete: complete,
    })
}
