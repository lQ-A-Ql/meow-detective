use domain::evidence_lineage::LineageDirection;
use domain::structure::canonical_identity_digest;
use rusqlite::params;

use super::{
    archive::{Index, Lookup},
    storage, AdjacencyQuery, EvidenceLineageRepo, EvidenceSupportLink, LineagePage,
    LineageRepoError, LineageRepoResult,
};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn adjacent(
        &self,
        query: &AdjacencyQuery<'_>,
    ) -> LineageRepoResult<LineagePage<EvidenceSupportLink>> {
        storage::consistent_read(self.conn, || self.adjacent_page(query))
    }

    fn adjacent_page(
        &self,
        query: &AdjacencyQuery<'_>,
    ) -> LineageRepoResult<LineagePage<EvidenceSupportLink>> {
        self.require_query_case(query.subject.case_id(), query.snapshot)?;
        if query.relations.len() > 8 {
            return Err(LineageRepoError::Limit("relation filters"));
        }
        let mut relations = query
            .relations
            .iter()
            .map(storage::tag)
            .collect::<LineageRepoResult<Vec<_>>>()?;
        relations.sort();
        relations.dedup();
        let subject_id = query.subject.canonical_id()?;
        let fingerprint = canonical_identity_digest(
            "lineage-direct-adjacency-query-v1",
            &(
                query.subject,
                query.direction,
                &relations,
                query.snapshot,
                query.page.limit,
                query.page.max_bytes,
            ),
        )?;
        query
            .page
            .validate(&fingerprint, query.snapshot.high_water())?;
        let (after, after_id) = query.page.after();
        let selector = match query.direction {
            LineageDirection::Forward => "input_ref_id",
            LineageDirection::Reverse => "subject_ref_id",
        };
        let sql = format!(
            "SELECT ledger_sequence,link_id,length(CAST(link_json AS BLOB)),link_json
             FROM evidence_support_links WHERE case_id=?1 AND {selector}=?2 AND ledger_sequence<=?3
                AND (?4='[]' OR relation_kind IN (SELECT value FROM json_each(?4)))
                AND (ledger_sequence>?5 OR (ledger_sequence=?5 AND link_id>?6))
             ORDER BY ledger_sequence,link_id LIMIT ?7",
        );
        self.merged_page(
            Lookup {
                case: query.subject.case_id(),
                source: query.subject.source(),
                key: &subject_id,
                index: match query.direction {
                    LineageDirection::Forward => Index::ByInput,
                    LineageDirection::Reverse => Index::BySubject,
                },
            },
            &sql,
            params![
                query.subject.case_id(),
                subject_id,
                query.snapshot.high_water(),
                storage::encode(&relations)?,
                after,
                after_id,
                u32::from(query.page.limit) + 1,
            ],
            &query.page,
            query.snapshot.high_water(),
            fingerprint,
            |row| {
                let json: String = row.get(3)?;
                let link: EvidenceSupportLink = storage::decode(&json)?;
                let id: String = row.get(1)?;
                if link.id != id
                    || link.canonical_id()? != id
                    || link.assertion.case_id() != query.subject.case_id()
                    || link.subject.case_id() != query.subject.case_id()
                    || link.input.case_id() != query.subject.case_id()
                {
                    return Err(LineageRepoError::Conflict("stored support link"));
                }
                Ok(link)
            },
            |record, _| {
                if !record.first_publication {
                    return Ok(vec![]);
                }
                record
                    .links()?
                    .into_iter()
                    .filter(|link| {
                        let endpoint = match query.direction {
                            LineageDirection::Forward => &link.input,
                            LineageDirection::Reverse => &link.subject,
                        };
                        endpoint == query.subject
                            && (query.relations.is_empty()
                                || query.relations.contains(&link.relation))
                    })
                    .map(|link| Ok((link.id.clone(), storage::encode(&link)?.len(), link)))
                    .collect()
            },
        )
    }
}
