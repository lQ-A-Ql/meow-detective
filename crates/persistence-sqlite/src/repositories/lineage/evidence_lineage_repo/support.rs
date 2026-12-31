use std::collections::{BTreeSet, VecDeque};

use domain::evidence_lineage::{
    AssertionSemanticVersion, LineageRelationKind, SupportGroup, SupportSemantics,
};
use rusqlite::params;

use super::{
    storage, EvidenceLineageRepo, EvidenceSupportLink, LineageRepoError, LineageRepoResult,
};

pub(super) struct PreparedSupportGroup {
    pub case_id: String,
    pub id: String,
    pub json: String,
    pub group: SupportGroup,
}

pub(super) struct PreparedSupportLink {
    pub link: EvidenceSupportLink,
    pub subject_id: String,
    pub input_id: String,
    pub relation_tag: String,
    pub json: String,
}

impl PreparedSupportGroup {
    pub(super) fn encoded_bytes(&self) -> usize {
        self.case_id
            .len()
            .saturating_add(self.id.len())
            .saturating_add(self.json.len())
    }
}

impl PreparedSupportLink {
    pub(super) fn encoded_bytes(&self) -> usize {
        self.link
            .id
            .len()
            .saturating_add(self.subject_id.len())
            .saturating_add(self.input_id.len())
            .saturating_add(self.relation_tag.len())
            .saturating_add(self.json.len())
    }
}

/// Pure identity and payload computation shared by ordinary publication and
/// pre-computed projection batches.
pub(super) fn prepare_support_entries(
    version: &AssertionSemanticVersion,
    relation: LineageRelationKind,
) -> LineageRepoResult<(Vec<PreparedSupportGroup>, Vec<PreparedSupportLink>)> {
    let definition = version.definition();
    let mut groups = Vec::with_capacity(definition.support_groups.len());
    let mut links = Vec::new();
    let mut grouped = BTreeSet::new();
    let subject_id = definition.subject.canonical_id()?;
    for group in &definition.support_groups {
        let group_id = group.canonical_id()?;
        let group_json = storage::encode(group)?;
        groups.push(PreparedSupportGroup {
            case_id: definition.case_id.clone(),
            id: group_id.clone(),
            json: group_json,
            group: group.clone(),
        });
        for (member, required_member) in group.members_with_requirement() {
            let input_id = member.evidence().canonical_id()?;
            grouped.insert(input_id.clone());
            let content_dependency = relation.requires_input();
            let required = content_dependency && required_member;
            let member_relation = match group.semantics() {
                SupportSemantics::AllRequired => LineageRelationKind::RequiredInput,
                SupportSemantics::SelectedReplica { .. } => LineageRelationKind::SelectedReplica,
                SupportSemantics::NativeRecovery { .. } => LineageRelationKind::NativeRecovery,
            };
            let resolved_relation = if content_dependency {
                member_relation
            } else {
                relation
            };
            let mut link = EvidenceSupportLink {
                id: String::new(),
                assertion: version.identity().clone(),
                subject: definition.subject.clone(),
                input: member.evidence().clone(),
                relation: resolved_relation,
                group_id: Some(group_id.clone()),
                member: Some(member.clone()),
                required,
            };
            link.id = link.canonical_id()?;
            let relation_tag = storage::tag(&link.relation)?;
            let json = storage::encode(&link)?;
            links.push(PreparedSupportLink {
                link,
                subject_id: subject_id.clone(),
                input_id,
                relation_tag,
                json,
            });
        }
    }
    let relation_tag = storage::tag(&relation)?;
    for input in &definition.fixed_inputs {
        let input_id = input.canonical_id()?;
        if grouped.contains(&input_id) {
            continue;
        }
        let mut link = EvidenceSupportLink {
            id: String::new(),
            assertion: version.identity().clone(),
            subject: definition.subject.clone(),
            input: input.clone(),
            relation,
            group_id: None,
            member: None,
            required: relation.requires_input(),
        };
        link.id = link.canonical_id()?;
        let json = storage::encode(&link)?;
        links.push(PreparedSupportLink {
            link,
            subject_id: subject_id.clone(),
            input_id,
            relation_tag: relation_tag.clone(),
            json,
        });
    }
    if links.len() > 4096 {
        return Err(LineageRepoError::Limit("assertion support links"));
    }
    Ok((groups, links))
}

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub(super) fn store_support_groups(
        &self,
        groups: &[PreparedSupportGroup],
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        for entry in groups {
            if let Some(prior) = self.support_group(&entry.case_id, &entry.id)? {
                if prior != entry.group {
                    return Err(LineageRepoError::Conflict("support group"));
                }
                continue;
            }
            self.conn
                .prepare_cached(
                    "INSERT INTO evidence_support_groups(case_id,group_id,group_json) VALUES(?1,?2,?3)",
                )?
                .execute(params![entry.case_id, entry.id, entry.json])?;
        }
        Ok(())
    }

    pub(super) fn store_support_links(
        &self,
        links: &[PreparedSupportLink],
        sequence: u64,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        for entry in links {
            let link = &entry.link;
            self.conn
                .prepare_cached(
                    "INSERT INTO evidence_support_links(
                    case_id,link_id,assertion_version_id,subject_ref_id,input_ref_id,
                    relation_kind,group_id,required,link_json,ledger_sequence
                 ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                )?
                .execute(params![
                    link.assertion.case_id(),
                    link.id,
                    link.assertion.version_id(),
                    entry.subject_id,
                    entry.input_id,
                    entry.relation_tag,
                    link.group_id,
                    link.required,
                    entry.json,
                    sequence,
                ])?;
        }
        Ok(())
    }

    pub(super) fn require_no_dependency_cycle(
        &self,
        links: &[PreparedSupportLink],
    ) -> LineageRepoResult<()> {
        for entry in links.iter().filter(|entry| entry.link.required) {
            self.check_cycle(
                entry.link.subject.case_id(),
                &entry.input_id,
                &entry.subject_id,
            )?;
        }
        Ok(())
    }

    fn check_cycle(
        &self,
        case_id: &str,
        input_id: &str,
        subject_id: &str,
    ) -> LineageRepoResult<()> {
        let mut pending = VecDeque::from([input_id.to_owned()]);
        let mut visited = BTreeSet::new();
        let mut edges = 0usize;
        while let Some(id) = pending.pop_front() {
            if id == subject_id {
                return Err(LineageRepoError::Binding("necessary dependency cycle"));
            }
            if !visited.insert(id.clone()) {
                continue;
            }
            if visited.len() > 4096 {
                return Err(LineageRepoError::Limit("dependency validation nodes"));
            }
            let mut statement = self.conn.prepare_cached(
                "SELECT DISTINCT input_ref_id FROM evidence_support_links
                    INDEXED BY idx_evidence_support_links_required_subject
                 WHERE case_id=?1 AND subject_ref_id=?2 AND required=1 LIMIT 16385",
            )?;
            let rows = statement.query_map(params![case_id, id], |row| row.get::<_, String>(0))?;
            for row in rows {
                edges += 1;
                if edges > 16384 {
                    return Err(LineageRepoError::Limit("dependency validation edges"));
                }
                pending.push_back(row?);
            }
        }
        Ok(())
    }
}
