use super::scratch::{check_cancel, ScratchSqlite};
use super::{
    cache::ReadView, read_verified_record, validate_seal, verified_cache::VerifiedIndexCache,
    Error, Index, IndexedRecord, NativeRecord, Registration, Result,
};
use persistence_fjall::{KeyspaceName, SourceStore};
use persistence_sqlite::repositories::{
    ArchivedSubjectInspect, HistoricalReferenceKeys, HistoricalReferenceLookup,
    PreparedArchiveLookup,
};
use rusqlite::{params, OptionalExtension};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::Path,
    rc::Rc,
    sync::{atomic::AtomicBool, Arc},
};

pub(super) mod assertions;
mod build;
mod filters;
mod inspect;
mod records;
mod references;

const CACHE_KIB: u32 = 49_152;
const SCHEMA_SQL: &str = "
    CREATE TABLE slots(archive INTEGER PRIMARY KEY);
    CREATE TABLE locations(
        family INTEGER NOT NULL,
        id TEXT NOT NULL,
        archive INTEGER NOT NULL,
        ordinal INTEGER NOT NULL,
        PRIMARY KEY(archive,family,id,ordinal)
    ) WITHOUT ROWID;
    CREATE TABLE inspection(
        archive INTEGER NOT NULL,
        ordinal INTEGER NOT NULL,
        body BLOB NOT NULL,
        assertion BLOB NOT NULL,
        PRIMARY KEY(archive,ordinal)
    ) WITHOUT ROWID;
";

fn family_code(index: Index) -> Option<u8> {
    match index {
        Index::Version => Some(0),
        Index::Reference => Some(2),
        Index::BySubject => Some(3),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct PreparedIndex {
    locator: Option<Rc<ScratchSqlite>>,
    registrations: Vec<Registration>,
    pending: Option<build::PendingArchive>,
    replacement: Option<Box<PreparedIndex>>,
    records: records::RecordWindow,
    filters: filters::SlotFilters,
    references: references::ReferenceViews,
    serial: u64,
    verified_meta_epoch: Option<u64>,
    warned_live_fallback: bool,
}

struct PreparedLookupHandle {
    index: Rc<RefCell<PreparedIndex>>,
    view: Rc<RefCell<Option<ReadView>>>,
    store: Arc<SourceStore>,
    serial: u64,
    count: usize,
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
        self.index
            .borrow_mut()
            .lookup(&self.store, &self.view, self.serial, self.count, id)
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
        let results = self
            .index
            .borrow()
            .inspect_subjects(self.count, case, source, ids)?;
        self.require_verified_epoch()?;
        Ok(results)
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
        self.index.borrow_mut().scan(
            &self.store,
            &self.view,
            self.serial,
            self.count,
            registration,
            index,
            key,
            after,
            limit,
            reverse,
        )
    }
}

pub(super) fn prepare(
    history: &Rc<RefCell<PreparedIndex>>,
    view: &Rc<RefCell<Option<ReadView>>>,
    root: &Path,
    store: Arc<SourceStore>,
    verified: &VerifiedIndexCache,
    registrations: &[Registration],
    cancel: &AtomicBool,
) -> Result<Rc<dyn PreparedArchiveLookup>> {
    let mut index = history.borrow_mut();
    index.advance(root, &store, verified, registrations, cancel, None)?;
    let serial = index.serial;
    Ok(Rc::new(PreparedLookupHandle {
        index: Rc::clone(history),
        view: Rc::clone(view),
        store,
        serial,
        count: registrations.len(),
    }))
}

impl PreparedIndex {
    pub(super) fn advance(
        &mut self,
        root: &Path,
        store: &SourceStore,
        verified: &VerifiedIndexCache,
        registrations: &[Registration],
        cancel: &AtomicBool,
        until: Option<std::time::Instant>,
    ) -> Result<bool> {
        check_cancel(cancel)?;
        let stable_epoch = store.database().meta_mutation_epoch();
        let epoch_matches = self.verified_meta_epoch == Some(stable_epoch);
        if epoch_matches && self.registrations.starts_with(registrations) {
            self.warned_live_fallback = false;
            return Ok(true);
        }
        let mismatch = self.pending.as_ref().is_some_and(|pending| {
            registrations.get(self.registrations.len()) != Some(&pending.registration)
        });
        if !epoch_matches || !registrations.starts_with(&self.registrations) || mismatch {
            return self.replace_history(root, store, verified, registrations, cancel, until);
        }
        self.extend(root, store, verified, registrations, cancel, until)
    }

    fn extend(
        &mut self,
        root: &Path,
        store: &SourceStore,
        verified: &VerifiedIndexCache,
        registrations: &[Registration],
        cancel: &AtomicBool,
        until: Option<std::time::Instant>,
    ) -> Result<bool> {
        let stable_epoch = self
            .verified_meta_epoch
            .ok_or(Error::ArchiveHistoryChanged)?;
        if self.locator.is_none() {
            self.locator = Some(Rc::new(ScratchSqlite::open(root, CACHE_KIB, SCHEMA_SQL)?));
        }
        let start = self.registrations.len();
        for (slot, registration) in registrations.iter().enumerate().skip(start) {
            if self.pending.is_none() {
                let (epoch, snapshot) = store.database().read_meta_snapshot();
                if epoch != stable_epoch {
                    return Err(Error::ArchiveHistoryChanged);
                }
                validate_seal(&snapshot, &registration.seal)?;
                self.pending = Some(build::PendingArchive::new(
                    registration.clone(),
                    snapshot,
                    verified.contains(epoch, &registration.seal.storage_key),
                    self.filters.reserve(registration.seal.count),
                ));
            }
            let complete = match self.advance_slot(slot, cancel, until) {
                Ok(complete) => complete,
                Err(error) => {
                    self.discard_pending()?;
                    return Err(error);
                }
            };
            if !complete {
                return Ok(false);
            }
            if store.database().meta_mutation_epoch() != stable_epoch {
                self.discard_pending()?;
                return Err(Error::ArchiveHistoryChanged);
            }
            // Committed scratch rows for the current slot stay outside every
            // lookup's prefix until both the index digest and Merkle root pass.
            verified.record(stable_epoch, &registration.seal.storage_key);
            self.registrations.push(registration.clone());
            self.filters
                .commit(self.pending.take().expect("verified archive").filter);
            if until.is_some_and(|end| std::time::Instant::now() >= end) {
                break;
            }
        }
        self.warned_live_fallback = false;
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveExactLocator",
            reused_archives = start, indexed_archives = self.registrations.len() - start,
            "prepared exact archive locations");
        Ok(self.registrations.len() == registrations.len())
    }

    fn advance_slot(
        &mut self,
        slot: usize,
        cancel: &AtomicBool,
        until: Option<std::time::Instant>,
    ) -> Result<bool> {
        let locator = self.locator.as_ref().expect("archive locator");
        let tx = locator.connection.unchecked_transaction()?;
        let pending = self.pending.as_mut().expect("current archive");
        let done = pending.advance(
            &tx,
            slot,
            &mut self.records,
            &mut self.references,
            cancel,
            until,
        )?;
        check_cancel(cancel)?;
        if done {
            tx.execute("INSERT INTO slots VALUES(?1)", [slot])?;
        }
        tx.commit()?;
        Ok(done)
    }

    fn discard_pending(&mut self) -> Result<()> {
        if let Some(locator) = &self.locator {
            for sql in [
                "DELETE FROM locations WHERE archive=?1",
                "DELETE FROM inspection WHERE archive=?1",
                "DELETE FROM slots WHERE archive=?1",
            ] {
                locator
                    .connection
                    .execute(sql, [self.registrations.len()])?;
            }
        }
        self.pending = None;
        self.records = records::RecordWindow::default();
        Ok(())
    }

    fn replace_history(
        &mut self,
        root: &Path,
        store: &SourceStore,
        verified: &VerifiedIndexCache,
        registrations: &[Registration],
        cancel: &AtomicBool,
        until: Option<std::time::Instant>,
    ) -> Result<bool> {
        let epoch = store.database().meta_mutation_epoch();
        let mut next = self.replacement.take().unwrap_or_default();
        if next.verified_meta_epoch != Some(epoch)
            || !registrations.starts_with(&next.registrations)
            || next.pending.as_ref().is_some_and(|pending| {
                registrations.get(next.registrations.len()) != Some(&pending.registration)
            })
        {
            *next = Self {
                verified_meta_epoch: Some(epoch),
                ..Self::default()
            };
        }
        if !next.extend(root, store, verified, registrations, cancel, until)? {
            self.replacement = Some(next);
            return Ok(false);
        }
        next.serial = self
            .serial
            .checked_add(1)
            .ok_or(Error::Limit("archive lookup history"))?;
        *self = *next;
        Ok(true)
    }

    fn lookup(
        &mut self,
        store: &SourceStore,
        view: &RefCell<Option<ReadView>>,
        serial: u64,
        count: usize,
        id: &str,
    ) -> Result<Option<(u64, NativeRecord)>> {
        if self.serial != serial || self.registrations.len() < count {
            return Err(Error::ArchiveHistoryChanged);
        }
        if count == 0 {
            return Ok(None);
        }
        let code = family_code(Index::Version).expect("version family code");
        let location: Option<(usize, u64)> = self
            .locator
            .as_ref()
            .expect("prepared archive locator")
            .connection
            .prepare_cached(
                "SELECT s.archive,l.ordinal FROM slots s CROSS JOIN locations l
                 WHERE s.archive<?3 AND l.archive=s.archive AND l.family=?1 AND l.id=?2
                 ORDER BY s.archive,l.ordinal LIMIT 1",
            )?
            .query_row(params![code, id, count], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        let Some((slot, ordinal)) = location else {
            return Ok(None);
        };
        let sequence = self.registrations[slot].sequence;
        let record = self.read_record(store, view, slot, Index::Version, id, ordinal)?;
        Ok(Some((sequence, record)))
    }

    #[allow(clippy::too_many_arguments)]
    fn scan(
        &mut self,
        store: &SourceStore,
        view: &RefCell<Option<ReadView>>,
        serial: u64,
        count: usize,
        registration: &Registration,
        index: Index,
        key: &str,
        after: Option<u64>,
        limit: usize,
        reverse: bool,
    ) -> Result<Option<Vec<IndexedRecord>>> {
        if self.serial != serial || self.registrations.len() < count {
            return Err(Error::ArchiveHistoryChanged);
        }
        let Some(slot) = self.registrations[..count]
            .iter()
            .position(|entry| entry == registration)
        else {
            return Ok(None);
        };
        if limit == 0 || limit > persistence_fjall::MAX_SCAN_PAGE_ENTRIES {
            return Err(Error::Invalid("archive scan limit"));
        }
        if (!reverse && after.is_some_and(|cursor| cursor >= registration.seal.count))
            || (reverse && after == Some(0))
        {
            return Ok(Some(Vec::new()));
        }
        let Some(code) = family_code(index) else {
            return Ok(None);
        };
        let after = after.filter(|cursor| *cursor <= registration.seal.count);
        let conn = &self
            .locator
            .as_ref()
            .expect("prepared archive locator")
            .connection;
        let ordinals = match (reverse, after) {
            (true, Some(cursor)) => conn
                .prepare_cached(
                    "SELECT ordinal FROM locations WHERE family=?1 AND id=?2 AND archive=?3
                     AND ordinal<?4 ORDER BY ordinal DESC LIMIT ?5",
                )?
                .query_map(params![code, key, slot, cursor, limit], |row| {
                    row.get::<_, u64>(0)
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?,
            (true, None) => conn
                .prepare_cached(
                    "SELECT ordinal FROM locations WHERE family=?1 AND id=?2 AND archive=?3
                     ORDER BY ordinal DESC LIMIT ?4",
                )?
                .query_map(params![code, key, slot, limit], |row| row.get::<_, u64>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?,
            (false, Some(cursor)) => conn
                .prepare_cached(
                    "SELECT ordinal FROM locations WHERE family=?1 AND id=?2 AND archive=?3
                     AND ordinal>?4 ORDER BY ordinal LIMIT ?5",
                )?
                .query_map(params![code, key, slot, cursor, limit], |row| {
                    row.get::<_, u64>(0)
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?,
            (false, None) => conn
                .prepare_cached(
                    "SELECT ordinal FROM locations WHERE family=?1 AND id=?2 AND archive=?3
                     ORDER BY ordinal LIMIT ?4",
                )?
                .query_map(params![code, key, slot, limit], |row| row.get::<_, u64>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?,
        };
        let records = ordinals
            .into_iter()
            .map(|ordinal| {
                Ok(IndexedRecord {
                    ordinal,
                    record: self.read_record(store, view, slot, index, key, ordinal)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(records))
    }

    fn read_record(
        &mut self,
        store: &SourceStore,
        view: &RefCell<Option<ReadView>>,
        slot: usize,
        index: Index,
        id: &str,
        ordinal: u64,
    ) -> Result<NativeRecord> {
        if self.is_cache_valid(store) {
            if let Some(bytes) = self.records.get(slot, ordinal) {
                let seal = &self.registrations[slot].seal;
                let record = super::super::scan::decode_record(seal, bytes)?;
                if !super::super::matches_index(&record, index, id)? {
                    return Err(Error::Conflict("archive index identity"));
                }
                return Ok(record);
            }
        }
        let seal = &self.registrations[slot].seal;
        let mut slot_view = view.borrow_mut();
        let view = slot_view.get_or_insert_with(|| ReadView::new(store));
        view.check_seal(store, seal)?;
        let key = super::super::index_key(&seal.storage_key, index, id, Some(ordinal))?;
        if view
            .snapshot
            .get(KeyspaceName::Meta, &key)
            .map_err(super::storage_error)?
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
