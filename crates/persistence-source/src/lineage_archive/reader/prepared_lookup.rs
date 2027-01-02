use super::scratch::check_cancel;
use super::{
    cache::ReadView, validate_seal, verified_cache::VerifiedIndexCache, Error, Index,
    IndexedRecord, NativeRecord, Registration, Result,
};
use persistence_fjall::SourceStore;
use persistence_sqlite::repositories::{
    ArchiveSeal, ArchivedSubjectInspect, HistoricalReferenceKeys, HistoricalReferenceLookup,
    PreparedArchiveLookup,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

pub(super) mod assertions;
mod build;
pub(in crate::lineage_archive) mod filters;
pub(in crate::lineage_archive::reader) mod inspect;
mod queries;
pub(in crate::lineage_archive::reader) mod references;
mod resume;

pub(super) struct VerifiedSlot {
    pub(super) seal: ArchiveSeal,
    pub(super) filter: Option<Rc<super::super::history::HistoryKeys>>,
}

#[derive(Default)]
pub(super) struct PreparedIndex {
    slots: HashMap<String, VerifiedSlot>,
    active_prefix: Vec<Registration>,
    pending: Option<build::PendingArchive>,
    replacement: Option<Box<PreparedIndex>>,
    continuing: std::rc::Weak<Vec<Registration>>,
    filters_used_words: usize,
    references: references::ReferenceViews,
    missing_case_slots: Vec<Registration>,
    serial: u64,
    verified_meta_epoch: Option<u64>,
}

struct PreparedLookupHandle {
    index: Rc<RefCell<PreparedIndex>>,
    view: Rc<RefCell<Option<ReadView>>>,
    store: Arc<SourceStore>,
    verified: Rc<VerifiedIndexCache>,
    registrations: Rc<Vec<Registration>>,
    serial: u64,
    strict_no_tx_scan: bool,
}

impl PreparedArchiveLookup for PreparedLookupHandle {
    fn require_verified_epoch(&self) -> Result<()> {
        let state = self.index.borrow();
        if state.serial != self.serial
            || state.verified_meta_epoch != Some(self.store.database().meta_mutation_epoch())
        {
            return Err(Error::ArchiveHistoryChanged);
        }
        Ok(())
    }

    fn lookup_version(&self, id: &str) -> Result<Option<(u64, NativeRecord)>> {
        self.require_verified_epoch()?;
        let result = self.index.borrow_mut().lookup(
            &self.store,
            &self.view,
            &self.verified,
            &self.registrations,
            self.strict_no_tx_scan,
            id,
        )?;
        self.require_verified_epoch()?;
        Ok(result)
    }

    fn prepare_reference_lookup(
        &self,
        scope: &domain::structure::SourceRevisionRef,
        registrations: &[Registration],
        cancel: &AtomicBool,
    ) -> Result<(Rc<HistoricalReferenceKeys>, Box<HistoricalReferenceLookup>)> {
        references::prepare(self, scope, registrations, cancel)
    }

    fn inspect_subjects(
        &self,
        case: &str,
        source: &domain::structure::SourceRevisionRef,
        ids: &[String],
    ) -> Result<HashMap<String, ArchivedSubjectInspect>> {
        self.require_verified_epoch()?;
        let results = self.index.borrow().inspect_subjects(
            &self.store,
            &self.view,
            &self.registrations,
            case,
            source,
            ids,
        )?;
        self.require_verified_epoch()?;
        Ok(results)
    }

    fn take_missing_slots(&self) -> Vec<Registration> {
        self.index.borrow_mut().take_missing_slots()
    }

    fn scan(
        &self,
        registration: &Registration,
        index: Index,
        key: &str,
        after: Option<u64>,
        limit: usize,
        reverse: bool,
    ) -> Result<Option<Vec<IndexedRecord>>> {
        self.require_verified_epoch()?;
        let results = self.index.borrow_mut().scan(
            &self.store,
            &self.view,
            &self.registrations,
            registration,
            index,
            key,
            after,
            limit,
            reverse,
        )?;
        self.require_verified_epoch()?;
        Ok(results)
    }
}

pub(super) fn prepare(
    history: &Rc<RefCell<PreparedIndex>>,
    view: &Rc<RefCell<Option<ReadView>>>,
    store: Arc<SourceStore>,
    verified: &Rc<VerifiedIndexCache>,
    registrations: &[Registration],
    cancel: &AtomicBool,
) -> Result<Rc<dyn PreparedArchiveLookup>> {
    let mut index = history.borrow_mut();
    index.advance(&store, verified, registrations, cancel, None)?;
    let serial = index.serial;
    Ok(Rc::new(PreparedLookupHandle {
        index: Rc::clone(history),
        view: Rc::clone(view),
        store,
        verified: Rc::clone(verified),
        registrations: Rc::new(registrations.to_vec()),
        serial,
        strict_no_tx_scan: false,
    }))
}

pub(super) fn prepare_scoped(
    history: &Rc<RefCell<PreparedIndex>>,
    view: &Rc<RefCell<Option<ReadView>>>,
    store: Arc<SourceStore>,
    verified: &Rc<VerifiedIndexCache>,
    case_registrations: &[Registration],
    verified_scope: &[Registration],
    cancel: &AtomicBool,
) -> Result<Rc<dyn PreparedArchiveLookup>> {
    let mut index = history.borrow_mut();
    index.advance_scoped(&store, verified, verified_scope, cancel, None)?;
    let serial = index.serial;
    Ok(Rc::new(PreparedLookupHandle {
        index: Rc::clone(history),
        view: Rc::clone(view),
        store,
        verified: Rc::clone(verified),
        registrations: Rc::new(case_registrations.to_vec()),
        serial,
        strict_no_tx_scan: true,
    }))
}

impl PreparedIndex {
    pub(super) fn verified_slot(&self, seal: &ArchiveSeal) -> Option<&VerifiedSlot> {
        self.slots
            .get(&seal.storage_key)
            .filter(|slot| &slot.seal == seal)
    }

    pub(super) fn has_verified_slot(&self, seal: &ArchiveSeal) -> bool {
        self.verified_slot(seal).is_some()
    }

    pub(super) fn reset_for_epoch(&mut self, epoch: u64) -> Result<()> {
        let next_serial = self
            .serial
            .checked_add(1)
            .ok_or(Error::Limit("archive lookup history"))?;
        *self = Self {
            serial: next_serial,
            verified_meta_epoch: Some(epoch),
            ..Self::default()
        };
        Ok(())
    }

    pub(in crate::lineage_archive::reader) fn filters_used_words(&self) -> usize {
        self.filters_used_words
    }

    pub(super) fn take_missing_slots(&mut self) -> Vec<Registration> {
        std::mem::take(&mut self.missing_case_slots)
    }

    pub(super) fn insert_verified_slot(
        &mut self,
        epoch: u64,
        seal: ArchiveSeal,
        filter: Option<Rc<super::super::history::HistoryKeys>>,
        scanned_references: bool,
    ) -> Result<()> {
        if self.verified_meta_epoch != Some(epoch) {
            self.reset_for_epoch(epoch)?;
        }
        if !scanned_references {
            self.references.mark_uncovered(&seal);
        }
        if !self.has_verified_slot(&seal) {
            if let Some(keys) = &filter {
                self.filters_used_words = self.filters_used_words.saturating_add(keys.words());
            }
            self.slots
                .insert(seal.storage_key.clone(), VerifiedSlot { seal, filter });
        }
        Ok(())
    }

    pub(super) fn ensure_slots(
        &mut self,
        store: &SourceStore,
        verified: &VerifiedIndexCache,
        registrations: &[Registration],
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<bool> {
        let started = Instant::now();
        let stable_epoch = self
            .verified_meta_epoch
            .ok_or(Error::ArchiveHistoryChanged)?;
        let mut reused = 0usize;
        let mut indexed = 0usize;
        let mut scanned_families = 0u64;
        let mut logical_kv_bytes = 0u64;
        let mut filter_slots = 0usize;
        for registration in registrations {
            if self.has_verified_slot(&registration.seal) {
                reused += 1;
                continue;
            }
            if self
                .pending
                .as_ref()
                .is_some_and(|p| p.registration != *registration)
            {
                self.pending = None;
            }
            if self.pending.is_none() {
                self.pending =
                    Some(self.start_pending_slot(store, verified, stable_epoch, registration)?);
            }
            let done = match self.pending.as_mut().expect("active archive").advance(
                &mut self.references,
                cancel,
                until,
            ) {
                Ok(done) => done,
                Err(error) => {
                    self.pending = None;
                    return Err(error);
                }
            };
            if !done {
                return Ok(false);
            }
            if store.database().meta_mutation_epoch() != stable_epoch {
                self.pending = None;
                return Err(Error::ArchiveHistoryChanged);
            }
            let finished = self.pending.take().expect("verified archive");
            scanned_families += finished.scanned_families;
            logical_kv_bytes += finished.logical_kv_bytes;
            let scanned_refs = finished.scanned_references;
            let filter = finished.finish();
            filter_slots += usize::from(filter.is_some());
            verified.record(stable_epoch, &registration.seal, filter.clone());
            self.insert_verified_slot(
                stable_epoch,
                registration.seal.clone(),
                filter,
                scanned_refs,
            )?;
            indexed += 1;
            if until.is_some_and(|end| Instant::now() >= end) {
                emit_locator_trace(
                    reused,
                    indexed,
                    scanned_families,
                    logical_kv_bytes,
                    self.slots.len(),
                    filter_slots,
                    started.elapsed().as_nanos() as u64,
                );
                return Ok(false);
            }
        }
        emit_locator_trace(
            reused,
            indexed,
            scanned_families,
            logical_kv_bytes,
            self.slots.len(),
            filter_slots,
            started.elapsed().as_nanos() as u64,
        );
        Ok(true)
    }

    fn start_pending_slot(
        &self,
        store: &SourceStore,
        verified: &VerifiedIndexCache,
        stable_epoch: u64,
        registration: &Registration,
    ) -> Result<build::PendingArchive> {
        let (epoch, snapshot) = store.database().read_meta_snapshot();
        if epoch != stable_epoch {
            return Err(Error::ArchiveHistoryChanged);
        }
        validate_seal(&snapshot, &registration.seal)?;
        let cached = verified
            .contains(epoch, &registration.seal)
            .then(|| verified.filter(epoch, &registration.seal));
        let allocated = cached
            .is_none()
            .then(|| filters::reserve(registration.seal.count, self.filters_used_words))
            .flatten();
        Ok(build::PendingArchive::new(
            registration.clone(),
            snapshot,
            cached,
            allocated,
        ))
    }
}

fn emit_locator_trace(
    reused_archives: usize,
    indexed_archives: usize,
    scanned_families: u64,
    logical_kv_bytes: u64,
    verified_slots: usize,
    filter_slots: usize,
    elapsed_ns: u64,
) {
    tracing::trace!(
        target: "meow_import_postprocess",
        stage = "lineageArchiveExactLocator",
        reused_archives,
        indexed_archives,
        scanned_families,
        logical_kv_bytes,
        verified_slots,
        filter_slots,
        scratch_bytes = 0u64,
        elapsed_ns,
        "prepared direct Fjall archive index slots"
    );
}
