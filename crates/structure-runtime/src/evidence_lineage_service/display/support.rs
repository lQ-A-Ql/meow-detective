use domain::evidence_lineage::{SupportGroup, SupportSemantics};
use persistence_sqlite::repositories::evidence_lineage_repo::{
    AssertionVersionRecord, EvidenceSupportLink,
};
use transport::dto::evidence_lineage::{
    EvidenceLineageSupportGroupDto, EvidenceLineageSupportMemberDto,
    EvidenceLineageSupportSemanticsDto, EvidenceLineageSupportSummaryDto,
};

use super::super::{EvidenceLineageQueryError as Error, Result};
use super::{reference, scope};

pub(in crate::evidence_lineage_service) fn project(
    record: &AssertionVersionRecord,
    link: &EvidenceSupportLink,
) -> Result<EvidenceLineageSupportSummaryDto> {
    if record.version.identity() != &link.assertion
        || record.version.definition().subject != link.subject
        || !record
            .version
            .definition()
            .fixed_inputs
            .contains(&link.input)
    {
        return Err(Error::InvalidStoredRecord);
    }
    let group = match (&link.group_id, &link.member) {
        (Some(id), Some(member)) => {
            let group = record
                .version
                .definition()
                .support_groups
                .iter()
                .map(|group| {
                    group
                        .canonical_id()
                        .map(|identity| (identity, group))
                        .map_err(|_| Error::InvalidStoredRecord)
                })
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .find(|(identity, _)| identity == id)
                .map(|(_, group)| group)
                .ok_or(Error::InvalidStoredRecord)?;
            if !group.members().contains(member)
                || member.evidence() != &link.input
                || (link.relation.requires_input()
                    && group.required_inputs().contains(&&link.input))
                    != link.required
            {
                return Err(Error::InvalidStoredRecord);
            }
            Some(group_summary(id, group)?)
        }
        (None, None) => None,
        _ => return Err(Error::InvalidStoredRecord),
    };
    let result = EvidenceLineageSupportSummaryDto {
        link_id: link.id.clone(),
        assertion_version_id: link.assertion.version_id().into(),
        relation: super::super::projection::public_relation(link.relation),
        subject: reference(&link.subject)?,
        input: reference(&link.input)?,
        required: link.required,
        group,
        member: link
            .member
            .as_ref()
            .map(|member| -> Result<_> {
                Ok(EvidenceLineageSupportMemberDto {
                    role: member.role().into(),
                    scope: scope(member.scope())?,
                    slot: member.slot(),
                })
            })
            .transpose()?,
    };
    result.validate().map_err(|_| Error::InvalidStoredRecord)?;
    Ok(result)
}

fn group_summary(id: &str, group: &SupportGroup) -> Result<EvidenceLineageSupportGroupDto> {
    let semantics = match group.semantics() {
        SupportSemantics::AllRequired => EvidenceLineageSupportSemanticsDto::AllRequired,
        SupportSemantics::SelectedReplica {
            selected,
            selection_witness_sha256,
        } => EvidenceLineageSupportSemanticsDto::SelectedReplica {
            selected: reference(selected)?,
            selection_witness_sha256: selection_witness_sha256.clone(),
        },
        SupportSemantics::NativeRecovery {
            algorithm,
            version_conditions,
        } => EvidenceLineageSupportSemanticsDto::NativeRecovery {
            algorithm_id: algorithm.id.clone(),
            algorithm_version: algorithm.version.clone(),
            parameters_sha256: algorithm.parameters_sha256.clone(),
            version_witness_sha256: algorithm.version_witness_sha256.clone(),
            version_conditions: version_conditions
                .iter()
                .map(|value| value.0.clone())
                .collect(),
        },
    };
    Ok(EvidenceLineageSupportGroupDto {
        group_id: id.into(),
        scope: scope(group.scope())?,
        semantics,
        member_count: group.members().len().to_string(),
    })
}
