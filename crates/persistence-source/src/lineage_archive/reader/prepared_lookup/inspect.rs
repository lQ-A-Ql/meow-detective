use std::{borrow::Cow, collections::HashMap};

use domain::{
    evidence_lineage::{EvidenceRef, LineageRelationKind},
    structure::SourceRevisionRef,
};
use persistence_fjall::SourceStore;
use persistence_sqlite::repositories::{ArchivedOutputAssertion, ArchivedSubjectInspect};
use rusqlite::params;
use serde::Deserialize;
use serde_json::value::RawValue;

use super::super::{registration::budget, Error, Index, Result};
use super::PreparedIndex;

pub(super) const INSPECTION_SQL: &str =
    "SELECT body FROM inspection WHERE archive=?1 AND ordinal=?2";

pub(super) fn read_fields<T>(
    query: &mut rusqlite::Statement<'_>,
    slot: usize,
    ordinal: u64,
    decode: impl FnOnce(&[u8]) -> Result<T>,
) -> Result<T> {
    let mut rows = query.query(params![slot, ordinal])?;
    let row = rows.next()?.ok_or(Error::Conflict("archive inspection"))?;
    let bytes = row
        .get_ref(0)?
        .as_blob()
        .map_err(|_| Error::Conflict("archive inspection"))?;
    decode(bytes)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubjectInspectRecord<'a> {
    #[serde(borrow)]
    version: InspectVersion<'a>,
    relation: LineageRelationKind,
    #[serde(borrow)]
    execution: InspectExecution<'a>,
    first_publication: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InspectVersion<'a> {
    #[serde(borrow)]
    identity: &'a RawValue,
    #[serde(borrow)]
    content_sha256: Cow<'a, str>,
    #[serde(borrow)]
    definition: InspectDefinition<'a>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InspectDefinition<'a> {
    #[serde(borrow)]
    subject: &'a RawValue,
    #[serde(borrow)]
    fixed_inputs: &'a RawValue,
}

#[derive(Deserialize)]
struct InspectExecution<'a> {
    #[serde(borrow)]
    subject: &'a RawValue,
    #[serde(borrow)]
    verification: InspectVerification<'a>,
}

#[derive(Deserialize)]
struct InspectVerification<'a> {
    #[serde(borrow)]
    receipt: InspectReceipt<'a>,
}

#[derive(Deserialize)]
struct InspectReceipt<'a> {
    #[serde(borrow)]
    id: Cow<'a, str>,
}

#[derive(Deserialize)]
struct DecodedInspect {
    subject: EvidenceRef,
    fixed_inputs: Vec<EvidenceRef>,
    execution_subject: EvidenceRef,
    relation: LineageRelationKind,
    first_publication: bool,
}

/// Store only the immutable fields needed to check prior subjects. No evidence
/// payload, coverage, native metadata or full execution proof is copied.
pub(super) fn project(
    bytes: &[u8],
    receipt: &str,
    out: &mut Vec<u8>,
    assertion: &mut Vec<u8>,
) -> Result<()> {
    let raw: SubjectInspectRecord<'_> = serde_json::from_slice(bytes)?;
    if raw.execution.verification.receipt.id != receipt {
        return Err(Error::Conflict("archive execution receipt"));
    }
    assertion.clear();
    serde_json::to_writer(
        assertion,
        &(
            raw.version.identity,
            raw.version.content_sha256,
            raw.relation,
        ),
    )?;
    out.clear();
    serde_json::to_writer(
        out,
        &(
            raw.version.definition.subject,
            raw.version.definition.fixed_inputs,
            raw.execution.subject,
            raw.relation,
            raw.first_publication,
        ),
    )?;
    Ok(())
}

impl DecodedInspect {
    fn matching_reference(&self, case: &str, id: &str) -> Result<EvidenceRef> {
        for reference in std::iter::once(&self.subject)
            .chain(&self.fixed_inputs)
            .chain(std::iter::once(&self.execution_subject))
        {
            if reference.case_id() == case && reference.canonical_id_str() == id {
                return Ok(reference.clone());
            }
        }
        Err(Error::Conflict("archive reference identity"))
    }
}

impl PreparedIndex {
    pub(super) fn is_cache_valid(&mut self, store: &SourceStore) -> bool {
        let current = store.database().meta_mutation_epoch();
        if self.verified_meta_epoch == Some(current) {
            return true;
        }
        if !self.warned_live_fallback {
            self.warned_live_fallback = true;
            tracing::warn!(
                target: "meow_import_postprocess",
                expected_meta_epoch = ?self.verified_meta_epoch,
                current_meta_epoch = current,
                visible_sequence = store.database().visible_sequence(),
                "PreparedIndex falling back to live Fjall verification"
            );
        }
        false
    }

    pub(super) fn inspect_subjects(
        &self,
        count: usize,
        case: &str,
        source: &SourceRevisionRef,
        ids: &[String],
    ) -> Result<HashMap<String, ArchivedSubjectInspect>> {
        if self.registrations.len() < count || case != source.case_id {
            return Err(Error::ArchiveHistoryChanged);
        }
        let mut out: HashMap<_, ArchivedSubjectInspect> = ids
            .iter()
            .map(|id| (id.clone(), ArchivedSubjectInspect::default()))
            .collect();
        if count == 0 || ids.is_empty() {
            return Ok(out);
        }
        let mut keys: Vec<_> = ids.iter().map(String::as_str).collect();
        keys.sort_unstable();
        keys.dedup();
        let slots: Vec<_> = (0..count)
            .filter(|&slot| {
                let seal = &self.registrations[slot].seal;
                seal.source_id == source.source_id && seal.revision == source.revision
            })
            .collect();
        let conn = &self.locator.as_ref().expect("archive locator").connection;
        let mut query = conn.prepare_cached(INSPECTION_SQL)?;
        let mut bytes = 0;
        for chunk in keys.chunks(256) {
            let mut references: HashMap<_, _> = self
                .reference_locations(&slots, chunk)?
                .into_iter()
                .map(|(slot, ordinal, id)| (id, (slot, ordinal)))
                .collect();
            for &slot in &slots {
                let registration = &self.registrations[slot];
                if registration.seal.kind != "native-processing" {
                    continue;
                }
                let wanted = self.filters.candidates(slot, Index::BySubject, chunk);
                if wanted.is_empty() {
                    continue;
                }
                visit_locations(conn, slot, &wanted, |id, ordinal| {
                    let record = decode(&mut query, slot, ordinal)?;
                    if record.subject.canonical_id_str() != id || record.subject.case_id() != case {
                        return Err(Error::Conflict("archive index identity"));
                    }
                    let entry = out.get_mut(id).expect("requested archive subject");
                    if references.get(id) == Some(&(slot, ordinal)) {
                        references.remove(id);
                        budget::charge(&mut bytes, budget::reference(&record.subject))?;
                        entry.matched_reference = Some(record.subject.clone());
                    }
                    if record.relation.requires_input() && record.first_publication {
                        if entry.outputs.len() >= 4096 {
                            return Err(Error::Limit("availability references"));
                        }
                        let output = ArchivedOutputAssertion {
                            assertion: record.execution_subject,
                            subject: record.subject,
                            fixed_inputs: record.fixed_inputs,
                            relation: record.relation,
                            ledger_sequence: registration.sequence,
                        };
                        budget::charge(&mut bytes, budget::output(&output))?;
                        entry.outputs.push(output);
                    }
                    Ok(())
                })?;
            }
            for (id, (slot, ordinal)) in references {
                let matched = decode(&mut query, slot, ordinal)?.matching_reference(case, id)?;
                budget::charge(&mut bytes, budget::reference(&matched))?;
                out.get_mut(id)
                    .expect("requested reference")
                    .matched_reference = Some(matched);
            }
        }
        Ok(out)
    }
}

fn decode(
    query: &mut rusqlite::Statement<'_>,
    slot: usize,
    ordinal: u64,
) -> Result<DecodedInspect> {
    read_fields(query, slot, ordinal, |bytes| {
        Ok(serde_json::from_slice(bytes)?)
    })
}

fn visit_locations(
    conn: &rusqlite::Connection,
    slot: usize,
    wanted: &[&str],
    mut visit: impl FnMut(&str, u64) -> Result<()>,
) -> Result<()> {
    let mut stmt = conn.prepare_cached(
        "SELECT id,ordinal FROM locations WHERE archive=?1 AND family=?2
         AND id IN (SELECT value FROM json_each(?3)) AND (id,ordinal)>(?4,?5)
         ORDER BY id,ordinal LIMIT 256",
    )?;
    let code = super::family_code(Index::BySubject).expect("subject family");
    let keys = serde_json::to_string(wanted)?;
    let mut cursor = (String::new(), 0u64);
    loop {
        let mut page = stmt
            .query_map(params![slot, code, keys, cursor.0, cursor.1], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if let Some(last) = page.last() {
            cursor.clone_from(last);
        }
        // Keep ordinal order within each subject while reading adjacent projections together.
        page.sort_unstable_by_key(|(_, ordinal)| *ordinal);
        for (id, ordinal) in &page {
            visit(id, *ordinal)?;
        }
        if page.len() < 256 {
            return Ok(());
        }
    }
}
