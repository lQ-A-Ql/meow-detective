use super::{EvidenceLineageQueryError as Error, Result};
use domain::evidence_lineage::{LineageSupport, LineageSupportGroup, SupportGroup};
use persistence_sqlite::repositories::AssertionVersionRecord;
use persistence_sqlite::repositories::EvidenceSupportLink;

pub(in crate::evidence_lineage_service) fn project(
    record: &AssertionVersionRecord,
    link: &EvidenceSupportLink,
) -> Result<LineageSupport> {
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
            let mut selected = None;
            for group in &record.version.definition().support_groups {
                if group
                    .canonical_id()
                    .map_err(|_| Error::InvalidStoredRecord)?
                    == *id
                {
                    selected = Some(group);
                    break;
                }
            }
            let group = selected.ok_or(Error::InvalidStoredRecord)?;
            if !group.members().contains(member)
                || member.evidence() != &link.input
                || (link.relation.requires_input()
                    && group.required_inputs().contains(&&link.input))
                    != link.required
            {
                return Err(Error::InvalidStoredRecord);
            }
            Some(group_summary(id, group))
        }
        (None, None) => None,
        _ => return Err(Error::InvalidStoredRecord),
    };
    Ok(LineageSupport {
        link_id: link.id.clone(),
        assertion: link.assertion.clone(),
        relation: link.relation,
        subject: link.subject.clone(),
        input: link.input.clone(),
        required: link.required,
        group,
        member: link.member.clone(),
    })
}

fn group_summary(id: &str, group: &SupportGroup) -> LineageSupportGroup {
    LineageSupportGroup {
        group_id: id.into(),
        scope: group.scope().clone(),
        semantics: group.semantics().clone(),
        member_count: group.members().len() as u64,
    }
}
