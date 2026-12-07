use domain::evidence_lineage::{
    LineageSupport, LineageSupportGroup, SupportGroup, SupportMember, SupportSemantics,
};

use crate::{proto::meow::lineage::v1 as wire, CommandError};

use super::display::{identity, reference, scope};

fn semantics(value: &SupportSemantics) -> Result<wire::SupportSemantics, CommandError> {
    use wire::support_semantics::Semantics;
    Ok(wire::SupportSemantics {
        semantics: Some(match value {
            SupportSemantics::AllRequired => Semantics::AllRequired(true),
            SupportSemantics::SelectedReplica {
                selected,
                selection_witness_sha256,
            } => Semantics::SelectedReplica(wire::SelectedReplica {
                selected: Some(reference(selected)?),
                selection_witness_sha256: selection_witness_sha256.clone(),
            }),
            SupportSemantics::NativeRecovery {
                algorithm,
                version_conditions,
            } => Semantics::NativeRecovery(wire::NativeRecovery {
                algorithm_id: algorithm.id.clone(),
                algorithm_version: algorithm.version.clone(),
                parameters_sha256: algorithm.parameters_sha256.clone(),
                version_witness_sha256: algorithm.version_witness_sha256.clone(),
                version_conditions: version_conditions
                    .iter()
                    .map(|value| value.0.clone())
                    .collect(),
            }),
        }),
    })
}

fn member(value: &SupportMember) -> Result<wire::SupportMember, CommandError> {
    Ok(wire::SupportMember {
        evidence: Some(reference(value.evidence())?),
        role: value.role().into(),
        scope: Some(scope(value.scope())),
        slot: value.slot(),
    })
}

pub(super) fn definition(value: &SupportGroup) -> Result<wire::SupportDefinition, CommandError> {
    Ok(wire::SupportDefinition {
        scope: Some(scope(value.scope())),
        semantics: Some(semantics(value.semantics())?),
        members: value
            .members()
            .iter()
            .map(member)
            .collect::<Result<_, _>>()?,
    })
}

fn group(value: &LineageSupportGroup) -> Result<wire::SupportGroup, CommandError> {
    Ok(wire::SupportGroup {
        group_id: value.group_id.clone(),
        scope: Some(scope(&value.scope)),
        member_count: value.member_count,
        semantics: Some(semantics(&value.semantics)?),
    })
}

pub(super) fn link(value: &LineageSupport) -> Result<wire::SupportSummary, CommandError> {
    Ok(wire::SupportSummary {
        link_id: value.link_id.clone(),
        assertion: Some(identity(&value.assertion)),
        relation: super::names::relation(value.relation).into(),
        subject: Some(reference(&value.subject)?),
        input: Some(reference(&value.input)?),
        required: value.required,
        group: value.group.as_ref().map(group).transpose()?,
        member: value.member.as_ref().map(member).transpose()?,
    })
}
