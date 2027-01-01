use std::{
    collections::{BTreeMap, HashMap, HashSet},
    rc::Rc,
    sync::atomic::AtomicBool,
};

use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    structure::SourceRevisionRef,
    FileEntryId,
};
use persistence_sqlite::repositories::{ArchiveSeal, HistoricalFileReference};
use rusqlite::params;
use serde::{de::IgnoredAny, Deserialize};

use super::{
    check_cancel, family_code, Error, HistoricalReferenceKeys, HistoricalReferenceLookup, Index,
    PreparedArchiveLookup, PreparedIndex, PreparedLookupHandle, Registration, Result,
};

#[derive(Default)]
pub(super) struct ReferenceViews {
    keys: Rc<HistoricalReferenceKeys>,
    scopes: BTreeMap<SourceRevisionRef, Rc<Vec<usize>>>,
}

impl ReferenceViews {
    pub(super) fn remember(&mut self, seal: &ArchiveSeal, id: &str) {
        // Incomplete slots may add positives, but only a verified prefix can answer a query.
        Rc::make_mut(&mut self.keys).remember(&seal.source_id, seal.revision, id);
    }
}

pub(super) fn prepare(
    handle: &PreparedLookupHandle,
    scope: &SourceRevisionRef,
    registrations: &[Registration],
    cancel: &AtomicBool,
) -> Result<(Rc<HistoricalReferenceKeys>, Box<HistoricalReferenceLookup>)> {
    check_cancel(cancel)?;
    handle.require_verified_epoch()?;
    let mut state = handle.index.borrow_mut();
    if registrations
        .windows(2)
        .any(|pair| pair[0].sequence >= pair[1].sequence)
    {
        return Err(Error::Conflict("archive registration order"));
    }
    let mut slots = Vec::with_capacity(registrations.len());
    for (slot, entry) in state.registrations[..handle.count].iter().enumerate() {
        check_cancel(cancel)?;
        if entry.seal.source_id != scope.source_id || entry.seal.revision != scope.revision {
            continue;
        }
        if registrations.get(slots.len()) != Some(entry) {
            return Err(Error::ArchiveHistoryChanged);
        }
        slots.push(slot);
    }
    if slots.len() != registrations.len() {
        return Err(Error::ArchiveHistoryChanged);
    }
    let keys = Rc::clone(&state.references.keys);
    let active = state.references.scopes.entry(scope.clone()).or_default();
    if **active != slots {
        *active = Rc::new(slots);
    }
    let slots = Rc::clone(active);
    let index = Rc::clone(&handle.index);
    let store = handle.store.clone();
    let scope = scope.clone();
    let serial = handle.serial;
    let lookup = move |ids: &[String]| {
        let state = index.borrow();
        if state.serial != serial
            || state.verified_meta_epoch != Some(store.database().meta_mutation_epoch())
            || !state
                .references
                .scopes
                .get(&scope)
                .is_some_and(|active| Rc::ptr_eq(active, &slots))
        {
            return Err(Error::ArchiveHistoryChanged);
        }
        state.file_references(&scope, &slots, ids)
    };
    Ok((keys, Box::new(lookup)))
}

impl PreparedIndex {
    fn file_references(
        &self,
        scope: &SourceRevisionRef,
        slots: &[usize],
        ids: &[String],
    ) -> Result<HashMap<String, HistoricalFileReference>> {
        let mut out = HashMap::with_capacity(ids.len());
        if slots.is_empty() || ids.is_empty() {
            return Ok(out);
        }
        let conn = &self.locator.as_ref().expect("verified locator").connection;
        let mut inspect = conn.prepare_cached(super::inspect::INSPECTION_SQL)?;
        for chunk in ids.chunks(256) {
            let keys: Vec<_> = chunk.iter().map(String::as_str).collect();
            let mut hits = self.reference_locations(slots, &keys)?;
            hits.sort_unstable();
            for (slot, ordinal, id) in hits {
                let file = super::inspect::read_fields(&mut inspect, slot, ordinal, |bytes| {
                    file_from_inspection(bytes, scope, id)
                })?;
                out.insert(id.to_owned(), file);
            }
        }
        Ok(out)
    }

    pub(super) fn reference_locations<'a>(
        &self,
        slots: &[usize],
        keys: &[&'a str],
    ) -> Result<Vec<(usize, u64, &'a str)>> {
        let conn = &self.locator.as_ref().expect("verified locator").connection;
        let mut locate = conn.prepare_cached(
            "SELECT w.key, (SELECT ordinal FROM locations
             WHERE archive=?2 AND family=?3 AND id=w.value ORDER BY ordinal LIMIT 1)
             FROM json_each(?1) w",
        )?;
        let code = family_code(Index::Reference).expect("reference family");
        let mut hits = Vec::new();
        let mut resolved = HashSet::new();
        let mut pending = keys.to_vec();
        // The newest registration wins, with the lowest ordinal inside that archive.
        for &slot in slots.iter().rev() {
            if pending.is_empty() {
                break;
            }
            let wanted = self.filters.candidates(slot, Index::Reference, &pending);
            if wanted.is_empty() {
                continue;
            }
            let mut rows = locate.query(params![serde_json::to_string(&wanted)?, slot, code])?;
            while let Some(row) = rows.next()? {
                if let Some(ordinal) = row.get::<_, Option<u64>>(1)? {
                    let id = wanted[row.get::<_, usize>(0)?];
                    if resolved.insert(id) {
                        hits.push((slot, ordinal, id));
                    }
                }
            }
            pending.retain(|id| !resolved.contains(id));
        }
        Ok(hits)
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum FileReference {
    File {
        generation: GenerationRef,
        file_entry_id: FileEntryId,
    },
    #[serde(other)]
    Other,
}

fn file_from_inspection(
    bytes: &[u8],
    scope: &SourceRevisionRef,
    id: &str,
) -> Result<HistoricalFileReference> {
    let (subject, inputs, execution, _, _): (
        FileReference,
        Vec<FileReference>,
        FileReference,
        IgnoredAny,
        IgnoredAny,
    ) = serde_json::from_slice(bytes)?;
    for reference in std::iter::once(subject).chain(inputs).chain([execution]) {
        if let FileReference::File {
            generation,
            file_entry_id,
        } = reference
        {
            if generation.source_revision() == scope
                && EvidenceRef::file(generation.clone(), file_entry_id.clone())?.canonical_id_str()
                    == id
            {
                return Ok(HistoricalFileReference {
                    generation,
                    file_entry_id,
                });
            }
        }
    }
    Err(Error::Conflict("archive reference identity"))
}

#[cfg(test)]
#[path = "../../../../tests/unit/lineage_archive_reference_lookup.rs"]
mod tests;
