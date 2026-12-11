use std::collections::{BTreeSet, VecDeque};

use domain::evidence_lineage::{
    AssertionSemanticVersion, EvidenceRef, LineageRelationKind, SupportSemantics,
};
use rusqlite::params;

use super::{
    storage, EvidenceLineageRepo, EvidenceSupportLink, LineageRepoError, LineageRepoResult,
};

impl EvidenceLineageRepo<'_> {
    pub(super) fn prepare_support_links(
        &self,
        version: &AssertionSemanticVersion,
        relation: LineageRelationKind,
    ) -> LineageRepoResult<Vec<EvidenceSupportLink>> {
        let definition = version.definition();
        let mut links = Vec::new();
        let mut grouped = BTreeSet::new();
        for group in &definition.support_groups {
            let group_id = group.canonical_id()?;
            self.store_support_group(definition.case_id.as_str(), &group_id, group)?;
            for (member, required_member) in group.members_with_requirement() {
                grouped.insert(member.evidence().canonical_id()?);
                let content_dependency = relation.requires_input();
                let required = content_dependency && required_member;
                let member_relation = match group.semantics() {
                    SupportSemantics::AllRequired => LineageRelationKind::RequiredInput,
                    SupportSemantics::SelectedReplica { .. } => {
                        LineageRelationKind::SelectedReplica
                    }
                    SupportSemantics::NativeRecovery { .. } => LineageRelationKind::NativeRecovery,
                };
                let mut link = EvidenceSupportLink {
                    id: String::new(),
                    assertion: version.identity().clone(),
                    subject: definition.subject.clone(),
                    input: member.evidence().clone(),
                    relation: if content_dependency {
                        member_relation
                    } else {
                        relation
                    },
                    group_id: Some(group_id.clone()),
                    member: Some(member.clone()),
                    required,
                };
                link.id = link.canonical_id()?;
                links.push(link);
            }
        }
        for input in &definition.fixed_inputs {
            if grouped.contains(&input.canonical_id()?) {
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
            links.push(link);
        }
        if links.len() > 4096 {
            return Err(LineageRepoError::Limit("assertion support links"));
        }
        Ok(links)
    }

    fn store_support_group(
        &self,
        case_id: &str,
        id: &str,
        group: &domain::evidence_lineage::SupportGroup,
    ) -> LineageRepoResult<()> {
        if let Some(prior) = self.support_group(case_id, id)? {
            if prior != *group {
                return Err(LineageRepoError::Conflict("support group"));
            }
            return Ok(());
        }
        self.conn
            .prepare_cached(
                "INSERT INTO evidence_support_groups(case_id,group_id,group_json) VALUES(?1,?2,?3)",
            )?
            .execute(params![case_id, id, storage::encode(group)?])?;
        Ok(())
    }

    pub(super) fn store_support_links(
        &self,
        links: &[EvidenceSupportLink],
        sequence: u64,
    ) -> LineageRepoResult<()> {
        for link in links {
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
                    link.subject.canonical_id()?,
                    link.input.canonical_id()?,
                    storage::tag(&link.relation)?,
                    link.group_id,
                    link.required,
                    storage::encode(link)?,
                    sequence,
                ])?;
        }
        Ok(())
    }

    pub(super) fn require_no_dependency_cycle(
        &self,
        links: &[EvidenceSupportLink],
    ) -> LineageRepoResult<()> {
        for link in links.iter().filter(|link| link.required) {
            self.check_cycle(&link.input, &link.subject)?;
        }
        Ok(())
    }

    fn check_cycle(&self, input: &EvidenceRef, subject: &EvidenceRef) -> LineageRepoResult<()> {
        let target = subject.canonical_id()?;
        let mut pending = VecDeque::from([input.canonical_id()?]);
        let mut visited = BTreeSet::new();
        let mut edges = 0usize;
        while let Some(id) = pending.pop_front() {
            if id == target {
                return Err(LineageRepoError::Binding("necessary dependency cycle"));
            }
            if !visited.insert(id.clone()) {
                continue;
            }
            if visited.len() > 4096 {
                return Err(LineageRepoError::Limit("dependency validation nodes"));
            }
            let mut statement = self.conn.prepare(
                "SELECT DISTINCT input_ref_id FROM evidence_support_links
                    INDEXED BY idx_evidence_support_links_required_subject
                 WHERE case_id=?1 AND subject_ref_id=?2 AND required=1 LIMIT 16385",
            )?;
            let rows = statement.query_map(params![subject.case_id(), id], |row| {
                row.get::<_, String>(0)
            })?;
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
