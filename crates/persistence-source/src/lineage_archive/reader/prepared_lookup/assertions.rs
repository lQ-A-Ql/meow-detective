use std::{collections::HashMap, rc::Rc, sync::atomic::AtomicBool, sync::Arc};

use domain::evidence_lineage::{AssertionIdentity, LineageRelationKind};
use persistence_fjall::SourceStore;
use persistence_sqlite::repositories::{
    ArchiveSeal, HistoricalAssertion, HistoricalAssertionLookup,
};
use serde::Deserialize;

use super::super::{
    super::history::HistoryKeys,
    fjall_body::read_archive_records,
    fjall_lookup::{query_archive_index, sorted_unique_by_encoded_id, HitPolicy},
    Reader,
};
use super::{check_cancel, Error, Index, ReadView, Registration, Result};

struct SlotEntry {
    seal: ArchiveSeal,
    filter: Option<Rc<HistoryKeys>>,
}

struct History {
    store: Arc<SourceStore>,
    view: Rc<std::cell::RefCell<Option<ReadView>>>,
    epoch: u64,
    slots: Vec<SlotEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssertionRecord {
    version: AssertionVersionFields,
    relation: LineageRelationKind,
    execution: ExecutionReceiptOnly,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssertionVersionFields {
    identity: AssertionIdentity,
    content_sha256: String,
}

#[derive(Deserialize)]
struct ExecutionReceiptOnly {
    verification: VerificationReceiptOnly,
}

#[derive(Deserialize)]
struct VerificationReceiptOnly {
    receipt: ReceiptIdOnly,
}

#[derive(Deserialize)]
struct ReceiptIdOnly {
    id: String,
}

pub(in super::super) fn prepare(
    reader: &Reader,
    registrations: &[Registration],
    cancel: &AtomicBool,
) -> Result<Box<dyn HistoricalAssertionLookup>> {
    check_cancel(cancel)?;
    for pair in registrations.windows(2) {
        let (left, right) = (&pair[0].seal, &pair[1].seal);
        if pair[0].sequence >= pair[1].sequence {
            return Err(Error::Conflict("archive history registration order"));
        }
        if left.source_id != right.source_id
            || left.revision != right.revision
            || left.kind != right.kind
        {
            return Err(Error::Conflict("archive history scope"));
        }
    }
    reader.lookup.borrow_mut().advance_scoped(
        &reader.store,
        &reader.verified_indexes,
        registrations,
        cancel,
        None,
    )?;
    let index = reader.lookup.borrow();
    let epoch = index
        .verified_meta_epoch
        .ok_or(Error::ArchiveHistoryChanged)?;
    let slots = registrations
        .iter()
        .map(|reg| {
            let slot = index
                .verified_slot(&reg.seal)
                .ok_or(Error::ArchiveHistoryChanged)?;
            Ok(SlotEntry {
                seal: reg.seal.clone(),
                filter: slot.filter.clone(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let history = History {
        store: Arc::clone(&reader.store),
        view: Rc::clone(&reader.view),
        epoch,
        slots,
    };
    history.require_current()?;
    Ok(Box::new(history))
}

impl HistoricalAssertionLookup for History {
    fn require_current(&self) -> Result<()> {
        if self.epoch != self.store.database().meta_mutation_epoch() {
            return Err(Error::ArchiveHistoryChanged);
        }
        Ok(())
    }

    fn lookup_many(
        &self,
        index: Index,
        ids: &[&str],
    ) -> Result<HashMap<String, HistoricalAssertion>> {
        self.require_current()?;
        let policy = match index {
            Index::Head => HitPolicy::MaxOrdinal,
            Index::Version => HitPolicy::MinOrdinal,
            _ => return Err(Error::Invalid("archive history index")),
        };
        let mut results = HashMap::new();
        if ids.is_empty() || self.slots.is_empty() {
            return Ok(results);
        }
        let sorted = sorted_unique_by_encoded_id(ids);
        let cancel = AtomicBool::new(false);
        let mut slot_view = self.view.borrow_mut();
        let view = slot_view.get_or_insert_with(|| ReadView::new(&self.store));
        if view.sequence_mismatch(&self.store) {
            *view = ReadView::new(&self.store);
        }
        let (hits_by_slot, total_hits, last_mode) =
            collect_assertion_hits(view, &self.slots, index, policy, &sorted, &cancel)?;
        let (body_records, body_bytes, body_mode) = read_matched_assertions(
            view,
            &self.slots,
            index,
            &sorted,
            hits_by_slot,
            &cancel,
            &mut results,
        )?;
        drop(slot_view);
        self.require_current()?;
        tracing::trace!(
            target: "meow_import_postprocess",
            stage = "lineageArchiveHistoryQuery",
            family = if index == Index::Head { "head" } else { "version" },
            requested_keys = ids.len(),
            distinct_keys = sorted.len(),
            index_mode = last_mode,
            hits = total_hits,
            ordered_record_reads = body_records,
            body_mode,
            logical_read_bytes = body_bytes,
            "queried direct Fjall assertion history"
        );
        Ok(results)
    }
}

type SlotHitList = Vec<(usize, Vec<(u64, usize)>)>;

fn collect_assertion_hits(
    view: &ReadView,
    slots: &[SlotEntry],
    index: Index,
    policy: HitPolicy,
    sorted: &[&str],
    cancel: &AtomicBool,
) -> Result<(SlotHitList, u64, &'static str)> {
    let mut pending = sorted.to_vec();
    let mut hits_by_slot = Vec::new();
    let mut total_hits = 0u64;
    let mut last_mode = "none";
    for step in 0..slots.len() {
        if pending.is_empty() {
            break;
        }
        let slot_idx = match index {
            Index::Head => slots.len() - step - 1,
            _ => step,
        };
        let slot = &slots[slot_idx];
        let wanted: Vec<&str> = pending
            .iter()
            .copied()
            .filter(|id| {
                slot.filter
                    .as_ref()
                    .is_none_or(|keys| !keys.excludes(index, id))
            })
            .collect();
        if wanted.is_empty() {
            continue;
        }
        let mut slot_hits = Vec::new();
        let stats = query_archive_index(
            &view.snapshot,
            &slot.seal,
            index,
            &wanted,
            policy,
            cancel,
            |wanted_idx, ordinal| {
                let key_idx = sorted
                    .binary_search_by(|k| {
                        super::super::super::history::cmp_encoded_id(k, wanted[wanted_idx])
                    })
                    .expect("wanted key in sorted slice");
                slot_hits.push((ordinal, key_idx));
                Ok(())
            },
        )?;
        if let Some(m) = stats.mode {
            last_mode = m.as_str();
        }
        if !slot_hits.is_empty() {
            total_hits += stats.hits;
            let matched_ids: std::collections::HashSet<&str> = slot_hits
                .iter()
                .map(|&(_, key_idx)| sorted[key_idx])
                .collect();
            pending.retain(|id| !matched_ids.contains(*id));
            hits_by_slot.push((slot_idx, slot_hits));
        }
    }
    Ok((hits_by_slot, total_hits, last_mode))
}

fn read_matched_assertions(
    view: &mut ReadView,
    slots: &[SlotEntry],
    index: Index,
    sorted: &[&str],
    hits_by_slot: Vec<(usize, Vec<(u64, usize)>)>,
    cancel: &AtomicBool,
    results: &mut HashMap<String, HistoricalAssertion>,
) -> Result<(u64, u64, &'static str)> {
    let mut body_records = 0u64;
    let mut body_bytes = 0u64;
    let mut body_mode = "none";
    for (slot_idx, mut hits) in hits_by_slot {
        let slot = &slots[slot_idx];
        hits.sort_unstable();
        let mut ordinals = Vec::with_capacity(hits.len());
        for &(ord, _) in &hits {
            if ordinals.last() != Some(&ord) {
                ordinals.push(ord);
            }
        }
        let mut hit_pos = 0usize;
        let stats = read_archive_records(
            &view.snapshot,
            &slot.seal,
            &ordinals,
            &mut view.proof_nodes,
            cancel,
            |ordinal, bytes| {
                let parsed = decode_assertion(&slot.seal, bytes)?;
                while hit_pos < hits.len() && hits[hit_pos].0 == ordinal {
                    let id = sorted[hits[hit_pos].1];
                    let actual = match index {
                        Index::Head => parsed.identity.logical_key(),
                        _ => parsed.identity.version_id(),
                    };
                    if actual != id {
                        return Err(Error::Conflict("archive history identity"));
                    }
                    results.insert(id.to_owned(), parsed.clone());
                    hit_pos += 1;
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
    Ok((body_records, body_bytes, body_mode))
}

fn decode_assertion(seal: &ArchiveSeal, bytes: &[u8]) -> Result<HistoricalAssertion> {
    let raw: AssertionRecord = serde_json::from_slice(bytes)?;
    if raw.execution.verification.receipt.id != seal.receipt_id {
        return Err(Error::Conflict("archive execution receipt"));
    }
    Ok(HistoricalAssertion {
        identity: raw.version.identity,
        content_sha256: raw.version.content_sha256,
        relation: raw.relation,
    })
}
