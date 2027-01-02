use std::{cell::RefCell, sync::atomic::AtomicBool};

use persistence_fjall::{KeyspaceName, ScanDirection, SourceStore};
use persistence_sqlite::repositories::ArchiveSeal;

use super::super::super::{history::parse_index_entry, index_key, storage_error};
use super::super::fjall_lookup::{family_prefix, query_archive_index, HitPolicy};
use super::super::{read_verified_record, Error, Index, IndexedRecord, NativeRecord, ReadView};
use super::{PreparedIndex, Registration, Result, VerifiedIndexCache};

impl PreparedIndex {
    pub(super) fn lookup(
        &mut self,
        store: &SourceStore,
        view_slot: &RefCell<Option<ReadView>>,
        verified: &VerifiedIndexCache,
        registrations: &[Registration],
        strict_no_tx_scan: bool,
        id: &str,
    ) -> Result<Option<(u64, NativeRecord)>> {
        let cancel = AtomicBool::new(false);
        for reg in registrations {
            if !self.has_verified_slot(&reg.seal) {
                if strict_no_tx_scan {
                    if !self.missing_case_slots.contains(reg) {
                        self.missing_case_slots.push(reg.clone());
                    }
                    return Err(Error::ArchiveHistoryChanged);
                }
                self.ensure_slots(store, verified, std::slice::from_ref(reg), &cancel, None)?;
            }
            let slot = self
                .verified_slot(&reg.seal)
                .ok_or(Error::ArchiveHistoryChanged)?;
            if slot
                .filter
                .as_ref()
                .is_some_and(|keys| keys.excludes(Index::Version, id))
            {
                continue;
            }
            let mut found = None;
            {
                let mut guard = view_slot.borrow_mut();
                let view = guard.get_or_insert_with(|| ReadView::new(store));
                if view.sequence_mismatch(store) {
                    *view = ReadView::new(store);
                }
                query_archive_index(
                    &view.snapshot,
                    &reg.seal,
                    Index::Version,
                    &[id],
                    HitPolicy::MinOrdinal,
                    &cancel,
                    |_, ordinal| {
                        found = Some(ordinal);
                        Ok(())
                    },
                )?;
            }
            if let Some(ordinal) = found {
                let record =
                    self.read_record(store, view_slot, &reg.seal, Index::Version, id, ordinal)?;
                return Ok(Some((reg.sequence, record)));
            }
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn scan(
        &mut self,
        store: &SourceStore,
        view_slot: &RefCell<Option<ReadView>>,
        registrations: &[Registration],
        registration: &Registration,
        index: Index,
        key: &str,
        after: Option<u64>,
        limit: usize,
        reverse: bool,
    ) -> Result<Option<Vec<IndexedRecord>>> {
        if !registrations.iter().any(|entry| entry == registration) {
            return Ok(None);
        }
        if limit == 0 || limit > persistence_fjall::MAX_SCAN_PAGE_ENTRIES {
            return Err(Error::Invalid("archive scan limit"));
        }
        if !matches!(index, Index::Reference | Index::BySubject | Index::Version) {
            return Ok(None);
        }
        if (!reverse && after.is_some_and(|cursor| cursor >= registration.seal.count))
            || (reverse && after == Some(0))
        {
            return Ok(Some(Vec::new()));
        }
        let seal = &registration.seal;
        let Some(slot) = self.verified_slot(seal) else {
            return Ok(None);
        };
        if !(seal.kind == "namespace" && index == Index::BySubject)
            && slot
                .filter
                .as_ref()
                .is_some_and(|keys| keys.excludes(index, key))
        {
            return Ok(Some(Vec::new()));
        }
        let fam_prefix = family_prefix(&seal.storage_key, index)?;
        let prefix = index_key(&seal.storage_key, index, key, None)?;
        let cursor = after
            .filter(|c| *c <= seal.count)
            .map(|c| index_key(&seal.storage_key, index, key, Some(c)))
            .transpose()?;
        let direction = if reverse {
            ScanDirection::Reverse
        } else {
            ScanDirection::Forward
        };
        let ordinals = {
            let mut guard = view_slot.borrow_mut();
            let view = guard.get_or_insert_with(|| ReadView::new(store));
            if view.sequence_mismatch(store) {
                *view = ReadView::new(store);
            }
            let page = view
                .snapshot
                .keyset_bounded(
                    KeyspaceName::Meta,
                    &prefix,
                    cursor.as_deref(),
                    direction,
                    limit,
                    8 * 1024 * 1024,
                )
                .map_err(storage_error)?;
            page.entries
                .iter()
                .map(|entry| {
                    let (parsed_id, ordinal) =
                        parse_index_entry(&fam_prefix, seal.count, &entry.key, &entry.value)?;
                    if parsed_id != key {
                        return Err(Error::Conflict("archive index identity"));
                    }
                    Ok(ordinal)
                })
                .collect::<Result<Vec<_>>>()?
        };
        let records = ordinals
            .into_iter()
            .map(|ordinal| {
                Ok(IndexedRecord {
                    ordinal,
                    record: self.read_record(store, view_slot, seal, index, key, ordinal)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(records))
    }

    fn read_record(
        &mut self,
        store: &SourceStore,
        view_slot: &RefCell<Option<ReadView>>,
        seal: &ArchiveSeal,
        index: Index,
        id: &str,
        ordinal: u64,
    ) -> Result<NativeRecord> {
        let mut guard = view_slot.borrow_mut();
        let view = guard.get_or_insert_with(|| ReadView::new(store));
        view.check_seal(store, seal)?;
        let key = index_key(&seal.storage_key, index, id, Some(ordinal))?;
        if view
            .snapshot
            .get(KeyspaceName::Meta, &key)
            .map_err(storage_error)?
            .as_deref()
            != Some(ordinal.to_be_bytes().as_slice())
        {
            return Err(Error::Conflict("archive index location"));
        }
        read_verified_record(
            &view.snapshot,
            &mut view.proof_nodes,
            seal,
            index,
            id,
            ordinal,
        )
    }
}
