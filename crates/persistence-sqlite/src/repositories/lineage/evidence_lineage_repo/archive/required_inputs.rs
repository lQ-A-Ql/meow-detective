use std::{collections::HashMap, time::Instant};

use domain::evidence_lineage::{AssertionIdentity, EvidenceRef};
use rusqlite::params;

use super::super::{
    storage, AssertionVersionRecord, EvidenceLineageRepo, LineageRepoError as Error,
    LineageRepoResult as Result,
};
use super::{
    register_support::{RegistrationBatch, OUTPUT_QUERY_SUBJECTS},
    ArchiveRegistrationInput, ArchivedOutputAssertion,
};

pub(in super::super) type ResolvedOutputs = Vec<(EvidenceRef, Vec<EvidenceRef>)>;
const BATCH_LIMIT: &str = "archive assertion batch bytes";

#[derive(Default)]
pub(super) struct CurrentAssertions {
    versions: HashMap<String, AssertionVersionRecord>,
    inputs: HashMap<String, Vec<EvidenceRef>>,
    bytes: usize,
}

#[derive(Default)]
pub(super) struct QueryStats {
    version_queries: usize,
    version_hits: usize,
    version_ns: u128,
    input_queries: usize,
    input_hits: usize,
    input_ns: u128,
}

impl QueryStats {
    pub(super) fn report(&self) {
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveAssertionBatch",
            version_queries = self.version_queries, version_hits = self.version_hits,
            version_ns = self.version_ns as u64, input_queries = self.input_queries,
            input_hits = self.input_hits, input_ns = self.input_ns as u64,
            "checked current assertion versions and required inputs");
    }
}

impl RegistrationBatch {
    pub(super) fn visit_assertions<M: crate::CaseWriteMode>(
        &mut self,
        repo: &EvidenceLineageRepo<'_, M>,
        case: &str,
        mut batch: &[ArchiveRegistrationInput<'_>],
        stats: &mut QueryStats,
        mut visit: impl FnMut(&Self, &ArchiveRegistrationInput<'_>) -> Result<()>,
    ) -> Result<()> {
        let mut size = batch.len();
        while !batch.is_empty() {
            let (part, rest) = batch.split_at(size.min(batch.len()));
            self.assertions = CurrentAssertions::default();
            match self.preload_assertions(repo, case, part, stats) {
                Err(Error::Limit(BATCH_LIMIT)) if part.len() > 1 => {
                    size = part.len() / 2;
                    continue;
                }
                result => result?,
            }
            for record in part {
                visit(self, record)?;
            }
            batch = rest;
        }
        Ok(())
    }

    fn preload_assertions<M: crate::CaseWriteMode>(
        &mut self,
        repo: &EvidenceLineageRepo<'_, M>,
        case: &str,
        batch: &[ArchiveRegistrationInput<'_>],
        stats: &mut QueryStats,
    ) -> Result<()> {
        let mut wanted = HashMap::new();
        for record in batch {
            for output in record.historical_outputs.unwrap_or_default() {
                let identity = assertion(output)?;
                if identity.case_id() != case || &output.subject != record.subject {
                    return Err(Error::Conflict("archive output subject"));
                }
                let subject = record.subject.canonical_id_str();
                if wanted
                    .insert(identity.version_id(), subject)
                    .is_some_and(|previous| previous != subject)
                {
                    return Err(Error::Conflict("archive input identity"));
                }
            }
        }
        let ids = wanted.keys().copied().collect::<Vec<_>>();
        for chunk in ids.chunks(OUTPUT_QUERY_SUBJECTS) {
            let start = Instant::now();
            let mut statement = repo.conn.prepare_cached(
                "SELECT w.value,v.version_json,v.relation_kind,v.ledger_sequence
                 FROM json_each(?2) w CROSS JOIN provenance_assertion_versions v
                 WHERE v.case_id=?1 AND v.version_id=w.value",
            )?;
            let mut rows = statement.query(params![case, serde_json::to_string(chunk)?])?;
            stats.version_queries += 1;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let json: String = row.get(1)?;
                self.assertions
                    .charge(json.len() + size_of::<AssertionVersionRecord>())?;
                let version = EvidenceLineageRepo::<M>::decode_sql_version(
                    case,
                    &id,
                    (json, row.get(2)?, row.get(3)?),
                )?;
                if version.version.definition().subject.canonical_id_str() != wanted[id.as_str()] {
                    return Err(Error::Conflict("archive input identity"));
                }
                self.assertions.versions.insert(id, version);
                stats.version_hits += 1;
            }
            stats.version_ns += start.elapsed().as_nanos();
        }
        // The earlier subject probe includes every required link present in this transaction.
        let linked = wanted
            .into_iter()
            .filter(|(_, subject)| self.outputs.contains(*subject))
            .collect::<Vec<_>>();
        for chunk in linked.chunks(OUTPUT_QUERY_SUBJECTS) {
            self.assertions.load_links(repo.conn, case, chunk, stats)?;
        }
        Ok(())
    }
}

fn assertion(output: &ArchivedOutputAssertion) -> Result<&AssertionIdentity> {
    output
        .assertion
        .assertion_identity()
        .ok_or(Error::Binding("archive assertion identity"))
}

impl CurrentAssertions {
    fn charge(&mut self, bytes: usize) -> Result<()> {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes > super::super::MAX_LINEAGE_PAGE_BYTES as usize {
            return Err(Error::Limit(BATCH_LIMIT));
        }
        Ok(())
    }

    fn load_links(
        &mut self,
        conn: &rusqlite::Connection,
        case: &str,
        keys: &[(&str, &str)],
        stats: &mut QueryStats,
    ) -> Result<()> {
        let start = Instant::now();
        let mut statement = conn.prepare_cached(
            "SELECT w.key,link.input_ref_id,r.reference_json,link.ledger_sequence,link.link_id
             FROM json_each(?2) w CROSS JOIN evidence_support_links link
                INDEXED BY idx_evidence_support_links_required_assertion
             LEFT JOIN lineage_evidence_refs r
                ON r.case_id=link.case_id AND r.ref_id=link.input_ref_id
             WHERE link.case_id=?1 AND link.required=1
                AND link.assertion_version_id=json_extract(w.value,'$[0]')
                AND link.subject_ref_id=json_extract(w.value,'$[1]')",
        )?;
        let mut rows = statement.query(params![case, serde_json::to_string(keys)?])?;
        stats.input_queries += 1;
        let mut pending = Vec::new();
        while let Some(row) = rows.next()? {
            let json: String = row.get(2)?;
            let link: String = row.get(4)?;
            self.charge(json.len() + link.len() + size_of::<EvidenceRef>())?;
            let input: EvidenceRef = storage::decode(&json)?;
            if input.case_id() != case || input.canonical_id_str() != row.get::<_, String>(1)? {
                return Err(Error::Conflict("reference identity"));
            }
            pending.push((row.get::<_, usize>(0)?, row.get::<_, u64>(3)?, link, input));
        }
        pending.sort_unstable_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
        for (position, _, _, input) in pending {
            let inputs = self.inputs.entry(keys[position].0.to_owned()).or_default();
            if inputs.len() >= 4096 {
                return Err(Error::Limit("availability references"));
            }
            inputs.push(input);
            stats.input_hits += 1;
        }
        stats.input_ns += start.elapsed().as_nanos();
        Ok(())
    }

    pub(super) fn resolve(&self, outputs: &[ArchivedOutputAssertion]) -> Result<ResolvedOutputs> {
        outputs
            .iter()
            .map(|output| {
                let identity = assertion(output)?;
                let version = identity.version_id();
                let (relation, fixed) = match self.versions.get(version) {
                    Some(saved) => {
                        if saved.version.identity() != identity
                            || saved.version.definition().subject != output.subject
                        {
                            return Err(Error::Conflict("archive input identity"));
                        }
                        (saved.relation, &saved.version.definition().fixed_inputs)
                    }
                    None => (output.relation, &output.fixed_inputs),
                };
                let mut children = vec![output.subject.clone()];
                if let Some(required) = self.inputs.get(version) {
                    children.extend_from_slice(required);
                } else if relation.requires_input() {
                    children.extend_from_slice(fixed);
                }
                Ok((output.assertion.clone(), children))
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/unit/archive_required_inputs.rs"]
mod tests;
