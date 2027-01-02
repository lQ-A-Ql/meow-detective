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
use persistence_fjall::SourceStore;
use persistence_sqlite::repositories::{
    ArchiveSeal, HistoricalFileReference, PreparedArchiveLookup,
};
use serde::Deserialize;

use super::super::super::history::cmp_encoded_id;
use super::super::fjall_body::read_archive_records;
use super::super::fjall_lookup::{query_archive_index, sorted_unique_by_encoded_id, HitPolicy};
use super::{
    check_cancel, Error, HistoricalReferenceKeys, HistoricalReferenceLookup, Index, PreparedIndex,
    PreparedLookupHandle, ReadView, Registration, Result,
};

type ReferenceHits = Vec<(usize, Vec<(u64, usize)>)>;

#[derive(Default)]
pub(super) struct ReferenceViews {
    keys: Rc<HistoricalReferenceKeys>,
    uncovered_scopes: HashSet<(String, u64)>,
    scopes: BTreeMap<SourceRevisionRef, Rc<Vec<Registration>>>,
}

impl ReferenceViews {
    pub(super) fn remember(&mut self, seal: &ArchiveSeal, id: &str) {
        Rc::make_mut(&mut self.keys).remember(&seal.source_id, seal.revision, id);
    }

    pub(super) fn mark_uncovered(&mut self, seal: &ArchiveSeal) {
        self.uncovered_scopes
            .insert((seal.source_id.clone(), seal.revision));
    }

    pub(super) fn keys_for(&self, scope: &SourceRevisionRef) -> Rc<HistoricalReferenceKeys> {
        if self
            .uncovered_scopes
            .contains(&(scope.source_id.clone(), scope.revision))
        {
            Rc::new(HistoricalReferenceKeys::uncovered())
        } else {
            Rc::clone(&self.keys)
        }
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
    let mut expected = Vec::with_capacity(registrations.len());
    for entry in handle.registrations.iter() {
        check_cancel(cancel)?;
        if entry.seal.source_id != scope.source_id || entry.seal.revision != scope.revision {
            continue;
        }
        if registrations.get(expected.len()) != Some(entry) {
            return Err(Error::ArchiveHistoryChanged);
        }
        expected.push(entry.clone());
    }
    if expected.len() != registrations.len() {
        return Err(Error::ArchiveHistoryChanged);
    }
    let keys = state.references.keys_for(scope);
    let active = state.references.scopes.entry(scope.clone()).or_default();
    if **active != expected {
        *active = Rc::new(expected);
    }
    let scoped = Rc::clone(active);
    let index = Rc::clone(&handle.index);
    let view = Rc::clone(&handle.view);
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
                .is_some_and(|active| Rc::ptr_eq(active, &scoped))
        {
            return Err(Error::ArchiveHistoryChanged);
        }
        state.file_references(&store, &view, &scope, &scoped, ids)
    };
    Ok((keys, Box::new(lookup)))
}

impl PreparedIndex {
    fn file_references(
        &self,
        store: &SourceStore,
        view_slot: &std::cell::RefCell<Option<ReadView>>,
        scope: &SourceRevisionRef,
        regs: &[Registration],
        ids: &[String],
    ) -> Result<HashMap<String, HistoricalFileReference>> {
        let mut out = HashMap::with_capacity(ids.len());
        if regs.is_empty() || ids.is_empty() {
            return Ok(out);
        }
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let sorted = sorted_unique_by_encoded_id(&refs);
        let cancel = AtomicBool::new(false);
        let mut view_guard = view_slot.borrow_mut();
        let view = view_guard.get_or_insert_with(|| ReadView::new(store));
        if view.sequence_mismatch(store) {
            *view = ReadView::new(store);
        }
        let hits_by_reg = self.reference_locations(view, regs, &sorted, &cancel)?;
        let mut body_records = 0u64;
        let mut body_bytes = 0u64;
        let mut body_mode = "none";
        let matched_archives = hits_by_reg.len();
        for (reg_idx, mut hits) in hits_by_reg {
            let seal = &regs[reg_idx].seal;
            hits.sort_unstable();
            let mut ordinals = Vec::with_capacity(hits.len());
            for &(ord, _) in &hits {
                if ordinals.last() != Some(&ord) {
                    ordinals.push(ord);
                }
            }
            let mut pos = 0usize;
            let stats = read_archive_records(
                &view.snapshot,
                seal,
                &ordinals,
                &mut view.proof_nodes,
                &cancel,
                |ordinal, bytes| {
                    let mut group_ids = Vec::new();
                    while pos < hits.len() && hits[pos].0 == ordinal {
                        group_ids.push(sorted[hits[pos].1]);
                        pos += 1;
                    }
                    let extracted = extract_files_for_record(seal, scope, bytes, &group_ids)?;
                    for (id, file) in extracted {
                        out.insert(id, file);
                    }
                    Ok(())
                },
            )?;
            body_records += stats.read_records;
            body_bytes += stats.logical_bytes;
            if let Some(m) = stats.mode {
                body_mode = m.as_str();
            }
        }
        tracing::trace!(
            target: "meow_import_postprocess",
            stage = "lineageArchiveHistoryQuery",
            family = "reference",
            requested_keys = ids.len(),
            distinct_keys = sorted.len(),
            matched_archives,
            ordered_record_reads = body_records,
            body_mode,
            logical_read_bytes = body_bytes,
            "queried direct Fjall file references"
        );
        Ok(out)
    }

    pub(super) fn reference_locations(
        &self,
        view: &ReadView,
        regs: &[Registration],
        sorted_keys: &[&str],
        cancel: &AtomicBool,
    ) -> Result<ReferenceHits> {
        let mut hits_by_reg = Vec::new();
        let mut pending = sorted_keys.to_vec();
        // Newest registration wins, with lowest ordinal inside that archive.
        for reg_idx in (0..regs.len()).rev() {
            if pending.is_empty() {
                break;
            }
            let reg = &regs[reg_idx];
            let slot = self
                .verified_slot(&reg.seal)
                .ok_or(Error::ArchiveHistoryChanged)?;
            let wanted: Vec<&str> = pending
                .iter()
                .copied()
                .filter(|id| {
                    slot.filter
                        .as_ref()
                        .is_none_or(|keys| !keys.excludes(Index::Reference, id))
                })
                .collect();
            if wanted.is_empty() {
                continue;
            }
            let mut hits = Vec::new();
            query_archive_index(
                &view.snapshot,
                &reg.seal,
                Index::Reference,
                &wanted,
                HitPolicy::MinOrdinal,
                cancel,
                |wanted_idx, ordinal| {
                    let key_idx = sorted_keys
                        .binary_search_by(|k| cmp_encoded_id(k, wanted[wanted_idx]))
                        .expect("wanted key in sorted slice");
                    hits.push((ordinal, key_idx));
                    Ok(())
                },
            )?;
            if !hits.is_empty() {
                let resolved: HashSet<&str> = hits
                    .iter()
                    .map(|&(_, key_idx)| sorted_keys[key_idx])
                    .collect();
                pending.retain(|id| !resolved.contains(*id));
                hits_by_reg.push((reg_idx, hits));
            }
        }
        Ok(hits_by_reg)
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(super) enum FileReference {
    File {
        generation: GenerationRef,
        file_entry_id: FileEntryId,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct NamespaceFileRecord {
    version: NamespaceVersion,
    execution: RecordExecutionReceipt,
}

#[derive(Deserialize)]
struct NamespaceVersion {
    definition: NamespaceDefinition,
}

#[derive(Deserialize)]
struct NamespaceDefinition {
    subject: FileReference,
}

#[derive(Deserialize)]
struct FullFileRecord {
    version: FullFileVersion,
    execution: FullFileExecution,
}

#[derive(Deserialize)]
struct FullFileVersion {
    definition: FullFileDefinition,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FullFileDefinition {
    subject: FileReference,
    fixed_inputs: Vec<FileReference>,
}

#[derive(Deserialize)]
struct FullFileExecution {
    subject: FileReference,
    verification: RecordVerificationReceipt,
}

#[derive(Deserialize)]
struct RecordExecutionReceipt {
    verification: RecordVerificationReceipt,
}

#[derive(Deserialize)]
struct RecordVerificationReceipt {
    receipt: RecordReceiptId,
}

#[derive(Deserialize)]
struct RecordReceiptId {
    id: String,
}

pub(in crate::lineage_archive::reader) fn extract_namespace_file(
    seal: &ArchiveSeal,
    scope: &SourceRevisionRef,
    bytes: &[u8],
    id: &str,
) -> Result<HistoricalFileReference> {
    let raw: NamespaceFileRecord = serde_json::from_slice(bytes)?;
    if raw.execution.verification.receipt.id != seal.receipt_id {
        return Err(Error::Conflict("archive execution receipt"));
    }
    match_file_reference(raw.version.definition.subject, scope, id)
        .ok_or(Error::Conflict("archive reference identity"))
}

pub(super) fn extract_files_for_record(
    seal: &ArchiveSeal,
    scope: &SourceRevisionRef,
    bytes: &[u8],
    ids: &[&str],
) -> Result<Vec<(String, HistoricalFileReference)>> {
    if seal.kind == "namespace" {
        let raw: NamespaceFileRecord = serde_json::from_slice(bytes)?;
        if raw.execution.verification.receipt.id != seal.receipt_id {
            return Err(Error::Conflict("archive execution receipt"));
        }
        let subject = raw.version.definition.subject;
        let mut found = Vec::with_capacity(ids.len());
        let FileReference::File {
            generation,
            file_entry_id,
        } = subject
        else {
            return Err(Error::Conflict("archive reference identity"));
        };
        let canonical = EvidenceRef::file(generation.clone(), file_entry_id.clone())?
            .canonical_id_str()
            .to_owned();
        if generation.source_revision() != scope {
            return Err(Error::Conflict("archive reference identity"));
        }
        let file = HistoricalFileReference {
            generation,
            file_entry_id,
        };
        for &id in ids {
            if canonical != id {
                return Err(Error::Conflict("archive reference identity"));
            }
            found.push((id.to_owned(), file.clone()));
        }
        return Ok(found);
    }
    let raw: FullFileRecord = serde_json::from_slice(bytes)?;
    if raw.execution.verification.receipt.id != seal.receipt_id {
        return Err(Error::Conflict("archive execution receipt"));
    }
    let mut files = Vec::new();
    for reference in std::iter::once(raw.version.definition.subject)
        .chain(raw.version.definition.fixed_inputs)
        .chain([raw.execution.subject])
    {
        if let FileReference::File {
            generation,
            file_entry_id,
        } = reference
        {
            if generation.source_revision() == scope {
                let canonical = EvidenceRef::file(generation.clone(), file_entry_id.clone())?
                    .canonical_id_str()
                    .to_owned();
                files.push((
                    canonical,
                    HistoricalFileReference {
                        generation,
                        file_entry_id,
                    },
                ));
            }
        }
    }
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
        let matched = files
            .iter()
            .find(|(canonical, _)| canonical == id)
            .ok_or(Error::Conflict("archive reference identity"))?;
        out.push((id.to_owned(), matched.1.clone()));
    }
    Ok(out)
}

fn match_file_reference(
    reference: FileReference,
    scope: &SourceRevisionRef,
    id: &str,
) -> Option<HistoricalFileReference> {
    let FileReference::File {
        generation,
        file_entry_id,
    } = reference
    else {
        return None;
    };
    if generation.source_revision() != scope {
        return None;
    }
    let canonical = EvidenceRef::file(generation.clone(), file_entry_id.clone()).ok()?;
    (canonical.canonical_id_str() == id).then_some(HistoricalFileReference {
        generation,
        file_entry_id,
    })
}

#[cfg(test)]
#[path = "../../../../tests/unit/lineage_archive_reference_lookup.rs"]
mod tests;
