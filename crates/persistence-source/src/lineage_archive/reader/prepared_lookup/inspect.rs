use std::{borrow::Cow, cell::RefCell, collections::HashMap, sync::OnceLock};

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
        if self.serial != serial || self.registrations.len() < count {
            return Err(Error::ArchiveHistoryChanged);
        }
        if count == 0 {
            return Ok(ArchivedSubjectInspect::default());
        }
        let ref_hit = self.find_reference_hit(count, source, id)?;
        let subject_hits = self.find_subject_hits(count, source, id)?;
        if self.is_cache_valid(store) {
            return self.inspect_cached(case, id, ref_hit, &subject_hits);
        }
        self.inspect_live(store, view, case, id, ref_hit, &subject_hits)
    }

    fn find_reference_hit(
        &self,
        count: usize,
        source: &SourceRevisionRef,
        id: &str,
    ) -> Result<Option<(usize, u64)>> {
        let conn = &self
            .locator
            .as_ref()
            .expect("prepared archive locator")
            .connection;
        let mut stmt = conn.prepare_cached(
            "SELECT archive,ordinal FROM locations WHERE family=2 AND id=?1 AND archive<?2
             ORDER BY archive DESC,ordinal ASC",
        )?;
        let mut rows = stmt.query(params![id, count])?;
        while let Some(row) = rows.next()? {
            let slot: usize = row.get(0)?;
            let ordinal: u64 = row.get(1)?;
            let seal = &self.registrations[slot].seal;
            if seal.source_id == source.source_id && seal.revision == source.revision {
                return Ok(Some((slot, ordinal)));
            }
        }
        Ok(None)
    }

    fn find_subject_hits(
        &self,
        count: usize,
        source: &SourceRevisionRef,
        id: &str,
    ) -> Result<Vec<(usize, u64)>> {
        let conn = &self
            .locator
            .as_ref()
            .expect("prepared archive locator")
            .connection;
        let mut stmt = conn.prepare_cached(
            "SELECT archive,ordinal FROM locations WHERE family=3 AND id=?1 AND archive<?2
             ORDER BY archive ASC,ordinal ASC",
        )?;
        let mut rows = stmt.query(params![id, count])?;
        let mut hits = Vec::new();
        while let Some(row) = rows.next()? {
            let slot: usize = row.get(0)?;
            let ordinal: u64 = row.get(1)?;
            let seal = &self.registrations[slot].seal;
            if seal.source_id == source.source_id
                && seal.revision == source.revision
                && seal.kind == "native-processing"
            {
                hits.push((slot, ordinal));
            }
        }
        Ok(hits)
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
        let mut ref_hits = self.find_reference_hits_batch(count, source, ids)?;
        let mut subject_hits = self.find_subject_hits_batch(count, source, ids)?;
        let cached = self.is_cache_valid(store);
        let mut work: Vec<_> = ids
            .iter()
            .map(|id| {
                let r_hit = ref_hits.remove(id);
                let s_hits = subject_hits.remove(id).unwrap_or_default();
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
            out.insert(id.clone(), inspected);
        }
        Ok(out)
    }

    fn find_reference_hits_batch(
        &self,
        count: usize,
        source: &SourceRevisionRef,
        ids: &[String],
    ) -> Result<HashMap<String, (usize, u64)>> {
        const WIDTH: usize = 256;
        static SQL: OnceLock<String> = OnceLock::new();
        let sql = SQL.get_or_init(|| {
            format!(
                "WITH wanted(id) AS (VALUES {})
                 SELECT l.id, l.archive, l.ordinal
                 FROM wanted CROSS JOIN locations l
                   ON l.family=2 AND l.id=wanted.id AND l.archive<?1",
                (2..=WIDTH + 1)
                    .map(|i| format!("(?{i})"))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        });
        let conn = &self
            .locator
            .as_ref()
            .expect("prepared archive locator")
            .connection;
        let mut stmt = conn.prepare_cached(sql)?;
        let mut out: HashMap<String, (usize, u64)> = HashMap::new();
        for chunk in ids.chunks(WIDTH) {
            let params_iter = chunk
                .iter()
                .map(|id| Some(id.as_str()))
                .chain(std::iter::repeat_n(None, WIDTH - chunk.len()))
                .collect::<Vec<_>>();
            let bindings = std::iter::once(&count as &dyn rusqlite::ToSql)
                .chain(params_iter.iter().map(|id| id as &dyn rusqlite::ToSql));
            let mut rows = stmt.query(rusqlite::params_from_iter(bindings))?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let slot: usize = row.get(1)?;
                let ordinal: u64 = row.get(2)?;
                let seal = &self.registrations[slot].seal;
                if seal.source_id != source.source_id || seal.revision != source.revision {
                    continue;
                }
                let replace = match out.get(&id) {
                    None => true,
                    Some(&(prev_slot, prev_ord)) => {
                        slot > prev_slot || (slot == prev_slot && ordinal < prev_ord)
                    }
                };
                if replace {
                    out.insert(id, (slot, ordinal));
                }
            }
        }
        Ok(out)
    }

    fn find_subject_hits_batch(
        &self,
        count: usize,
        source: &SourceRevisionRef,
        ids: &[String],
    ) -> Result<HashMap<String, Vec<(usize, u64)>>> {
        const WIDTH: usize = 256;
        static SQL: OnceLock<String> = OnceLock::new();
        let sql = SQL.get_or_init(|| {
            format!(
                "WITH wanted(id) AS (VALUES {})
                 SELECT l.id, l.archive, l.ordinal
                 FROM wanted CROSS JOIN locations l
                   ON l.family=3 AND l.id=wanted.id AND l.archive<?1",
                (2..=WIDTH + 1)
                    .map(|i| format!("(?{i})"))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        });
        let conn = &self
            .locator
            .as_ref()
            .expect("prepared archive locator")
            .connection;
        let mut stmt = conn.prepare_cached(sql)?;
        let mut out: HashMap<String, Vec<(usize, u64)>> = HashMap::new();
        for chunk in ids.chunks(WIDTH) {
            let params_iter = chunk
                .iter()
                .map(|id| Some(id.as_str()))
                .chain(std::iter::repeat_n(None, WIDTH - chunk.len()))
                .collect::<Vec<_>>();
            let bindings = std::iter::once(&count as &dyn rusqlite::ToSql)
                .chain(params_iter.iter().map(|id| id as &dyn rusqlite::ToSql));
            let mut rows = stmt.query(rusqlite::params_from_iter(bindings))?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let slot: usize = row.get(1)?;
                let ordinal: u64 = row.get(2)?;
                let seal = &self.registrations[slot].seal;
                if seal.source_id == source.source_id
                    && seal.revision == source.revision
                    && seal.kind == "native-processing"
                {
                    out.entry(id).or_default().push((slot, ordinal));
                }
            }
        }
        for hits in out.values_mut() {
            hits.sort_unstable();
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
