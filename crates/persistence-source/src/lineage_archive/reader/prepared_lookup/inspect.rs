use std::{borrow::Cow, cell::RefCell, collections::HashMap};

use domain::{
    evidence_lineage::{EvidenceRef, LineageRelationKind},
    structure::SourceRevisionRef,
};
use persistence_fjall::SourceStore;
use persistence_sqlite::repositories::{ArchivedOutputAssertion, ArchivedSubjectInspect};
use rusqlite::params;
use serde::Deserialize;
use serde_json::value::RawValue;

use super::super::{cache::ReadView, Error, Index, Result};
use super::PreparedIndex;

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
struct InspectVersion<'a> {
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

#[derive(Default)]
struct Matches {
    reference: Option<(usize, u64)>,
    subjects: Vec<(usize, u64)>,
}

/// Store only the immutable fields needed to check prior subjects. No evidence
/// payload, coverage, native metadata or full execution proof is copied.
pub(super) fn project(bytes: &[u8], receipt: &str, out: &mut Vec<u8>) -> Result<()> {
    let raw: SubjectInspectRecord<'_> = serde_json::from_slice(bytes)?;
    if raw.execution.verification.receipt.id != receipt {
        return Err(Error::Conflict("archive execution receipt"));
    }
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
    fn matching_reference(&self, case: &str, id: &str) -> Result<Option<EvidenceRef>> {
        for reference in std::iter::once(&self.subject)
            .chain(&self.fixed_inputs)
            .chain(std::iter::once(&self.execution_subject))
        {
            if reference.case_id() == case && reference.canonical_id()? == id {
                return Ok(Some(reference.clone()));
            }
        }
        Ok(None)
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

    #[allow(clippy::too_many_arguments)]
    pub(super) fn inspect_subject(
        &mut self,
        store: &SourceStore,
        view: &RefCell<Option<ReadView>>,
        serial: u64,
        count: usize,
        case: &str,
        source: &SourceRevisionRef,
        id: &str,
    ) -> Result<ArchivedSubjectInspect> {
        Ok(self
            .inspect_subjects(store, view, serial, count, case, source, &[id.to_owned()])?
            .remove(id)
            .unwrap_or_default())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn inspect_subjects(
        &mut self,
        store: &SourceStore,
        view: &RefCell<Option<ReadView>>,
        serial: u64,
        count: usize,
        case: &str,
        source: &SourceRevisionRef,
        ids: &[String],
    ) -> Result<HashMap<String, ArchivedSubjectInspect>> {
        if self.serial != serial || self.registrations.len() < count {
            return Err(Error::ArchiveHistoryChanged);
        }
        let mut out = HashMap::with_capacity(ids.len());
        if count == 0 || ids.is_empty() {
            return Ok(out);
        }
        let matches = self.find_matches(count, source, ids)?;
        let cached = self.is_cache_valid(store);
        let mut work: Vec<_> = matches
            .into_iter()
            .map(|(id, hits)| {
                let r_hit = hits.reference;
                let s_hits = hits.subjects;
                let key = r_hit.or_else(|| s_hits.first().copied());
                (key, id, r_hit, s_hits)
            })
            .collect();
        if cached {
            work.sort_unstable_by_key(|(key, ..)| *key);
        }
        for (_, id, r_hit, s_hits) in work {
            let inspected = if cached {
                self.inspect_cached(case, id, r_hit, &s_hits)?
            } else {
                self.inspect_live(store, view, case, id, r_hit, &s_hits)?
            };
            out.insert(id.to_owned(), inspected);
        }
        Ok(out)
    }

    fn find_matches<'a>(
        &self,
        count: usize,
        source: &SourceRevisionRef,
        ids: &'a [String],
    ) -> Result<HashMap<&'a str, Matches>> {
        let mut out: HashMap<_, _> = ids
            .iter()
            .map(|id| (id.as_str(), Matches::default()))
            .collect();
        let mut keys: Vec<_> = out.keys().copied().collect();
        keys.sort_unstable();
        let conn = &self.locator.as_ref().expect("archive locator").connection;
        let mut stmt = conn.prepare_cached(
            "SELECT w.key,l.ordinal FROM json_each(?1) w CROSS JOIN locations l
             WHERE l.archive=?2 AND l.family=?3 AND l.id=w.value",
        )?;
        for chunk in keys.chunks(256) {
            for (slot, registration) in self.registrations[..count].iter().enumerate() {
                let seal = &registration.seal;
                if seal.source_id != source.source_id || seal.revision != source.revision {
                    continue;
                }
                for index in [Index::Reference, Index::BySubject] {
                    if index == Index::BySubject && seal.kind != "native-processing" {
                        continue;
                    }
                    let wanted = self.filters.candidates(slot, index, chunk);
                    if wanted.is_empty() {
                        continue;
                    }
                    let code = super::family_code(index).expect("indexed archive family");
                    let mut rows =
                        stmt.query(params![serde_json::to_string(&wanted)?, slot, code])?;
                    while let Some(row) = rows.next()? {
                        let id = wanted[row.get::<_, usize>(0)?];
                        let hits = out.get_mut(id).expect("requested archive subject");
                        let ordinal: u64 = row.get(1)?;
                        if index == Index::BySubject {
                            hits.subjects.push((slot, ordinal));
                        } else if hits
                            .reference
                            .is_none_or(|(old, n)| slot > old || ordinal < n)
                        {
                            hits.reference = Some((slot, ordinal));
                        }
                    }
                }
            }
        }
        for hits in out.values_mut() {
            hits.subjects.sort_unstable();
        }
        Ok(out)
    }

    fn decode_cached_inspect(&self, slot: usize, ordinal: u64) -> Result<DecodedInspect> {
        let conn = &self.locator.as_ref().expect("archive locator").connection;
        let mut query =
            conn.prepare_cached("SELECT body FROM inspection WHERE archive=?1 AND ordinal=?2")?;
        let mut rows = query.query(params![slot, ordinal])?;
        let row = rows.next()?.ok_or(Error::Conflict("archive inspection"))?;
        let bytes = row
            .get_ref(0)?
            .as_blob()
            .map_err(|_| Error::Conflict("archive inspection"))?;
        Ok(serde_json::from_slice(bytes)?)
    }

    fn inspect_cached(
        &mut self,
        case: &str,
        id: &str,
        ref_hit: Option<(usize, u64)>,
        subject_hits: &[(usize, u64)],
    ) -> Result<ArchivedSubjectInspect> {
        let mut out = ArchivedSubjectInspect::default();
        let ref_record = if let Some((slot, ordinal)) = ref_hit {
            let record = self.decode_cached_inspect(slot, ordinal)?;
            let matched = record
                .matching_reference(case, id)?
                .ok_or(Error::Conflict("archive reference identity"))?;
            out.matched_reference = Some(matched);
            Some(record)
        } else {
            None
        };
        for &(slot, ordinal) in subject_hits {
            let owned;
            let record = if ref_hit == Some((slot, ordinal)) {
                ref_record.as_ref().expect("decoded reference hit")
            } else {
                owned = self.decode_cached_inspect(slot, ordinal)?;
                &owned
            };
            if record.subject.canonical_id()? != id {
                return Err(Error::Conflict("archive index identity"));
            }
            if record.relation.requires_input() && record.first_publication {
                out.outputs.push(ArchivedOutputAssertion {
                    assertion: record.execution_subject.clone(),
                    subject: record.subject.clone(),
                    fixed_inputs: record.fixed_inputs.clone(),
                    relation: record.relation,
                    ledger_sequence: self.registrations[slot].sequence,
                });
                if out.outputs.len() > 4096 {
                    return Err(Error::Limit("availability references"));
                }
            }
        }
        Ok(out)
    }

    fn inspect_live(
        &mut self,
        store: &SourceStore,
        view: &RefCell<Option<ReadView>>,
        case: &str,
        id: &str,
        ref_hit: Option<(usize, u64)>,
        subject_hits: &[(usize, u64)],
    ) -> Result<ArchivedSubjectInspect> {
        let mut out = ArchivedSubjectInspect::default();
        if let Some((slot, ordinal)) = ref_hit {
            let record = self.read_record(store, view, slot, Index::Reference, id, ordinal)?;
            let mut matched = None;
            for reference in record.references() {
                if reference.case_id() == case && reference.canonical_id()? == id {
                    matched = Some(reference.clone());
                    break;
                }
            }
            out.matched_reference =
                Some(matched.ok_or(Error::Conflict("archive reference identity"))?);
        }
        for &(slot, ordinal) in subject_hits {
            let record = self.read_record(store, view, slot, Index::BySubject, id, ordinal)?;
            if record.relation.requires_input() && record.first_publication {
                let def = record.version.definition();
                out.outputs.push(ArchivedOutputAssertion {
                    assertion: record.execution.subject().clone(),
                    subject: def.subject.clone(),
                    fixed_inputs: def.fixed_inputs.clone(),
                    relation: record.relation,
                    ledger_sequence: self.registrations[slot].sequence,
                });
                if out.outputs.len() > 4096 {
                    return Err(Error::Limit("availability references"));
                }
            }
        }
        Ok(out)
    }
}
