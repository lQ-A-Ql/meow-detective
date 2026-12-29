use super::super::{family, history, index_key, scan};
use super::scratch::{check_cancel, ScratchSqlite};
use super::{
    cache::ReadView, read_verified_record, validate_seal, Error, Index, IndexedRecord,
    NativeRecord, Registration, Result,
};
use persistence_fjall::{KeyspaceName, SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::{ArchivedSubjectInspect, PreparedArchiveLookup};
use rusqlite::{params, OptionalExtension, Transaction};
use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    sync::{atomic::AtomicBool, Arc},
};

mod inspect;

const CACHE_KIB: u32 = 65_536;
const SCHEMA_SQL: &str = "
    CREATE TABLE locations(
        family INTEGER NOT NULL,
        id TEXT NOT NULL,
        archive INTEGER NOT NULL,
        ordinal INTEGER NOT NULL,
        PRIMARY KEY(family,id,archive,ordinal)
    ) WITHOUT ROWID;
    CREATE TABLE records(
        id INTEGER PRIMARY KEY,
        bytes BLOB NOT NULL
    );
";

fn family_code(index: Index) -> Option<u8> {
    match index {
        Index::Version => Some(0),
        Index::Head => Some(1),
        Index::Reference => Some(2),
        Index::BySubject => Some(3),
        _ => None,
    }
}

fn family_name_code(name: &str) -> Option<u8> {
    match name {
        "lineage.version.v1" => Some(0),
        "lineage.head.v1" => Some(1),
        "lineage.reference.v1" => Some(2),
        "lineage.by-subject.v1" => Some(3),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct PreparedIndex {
    locator: Option<ScratchSqlite>,
    registrations: Vec<Registration>,
    slot_bases: Vec<i64>,
    next_record_id: i64,
    last_record: Option<(usize, u64, NativeRecord)>,
    serial: u64,
    verified_sequence: Option<u64>,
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
    fn lookup_version(&self, id: &str) -> Result<Option<(u64, NativeRecord)>> {
        self.index
            .borrow_mut()
            .lookup(&self.store, &self.view, self.serial, self.count, id)
    }

    fn inspect_subject(
        &self,
        case: &str,
        source: &domain::structure::SourceRevisionRef,
        id: &str,
    ) -> Result<ArchivedSubjectInspect> {
        self.index.borrow_mut().inspect_subject(
            &self.store,
            &self.view,
            self.serial,
            self.count,
            case,
            source,
            id,
        )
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
    registrations: &[Registration],
    cancel: &AtomicBool,
) -> Result<Rc<dyn PreparedArchiveLookup>> {
    let serial = history
        .borrow_mut()
        .update(root, &store, registrations, cancel)?;
    Ok(Rc::new(PreparedLookupHandle {
        index: Rc::clone(history),
        view: Rc::clone(view),
        store,
        serial,
        count: registrations.len(),
    }))
}

impl PreparedIndex {
    fn update(
        &mut self,
        root: &Path,
        store: &SourceStore,
        registrations: &[Registration],
        cancel: &AtomicBool,
    ) -> Result<u64> {
        check_cancel(cancel)?;
        let (before, snapshot, after) = {
            let mut attempt = 0;
            loop {
                let before = store.database().visible_sequence();
                let snapshot = store.database().read_snapshot();
                let after = store.database().visible_sequence();
                if before == after || attempt >= 2 {
                    break (before, snapshot, after);
                }
                attempt += 1;
            }
        };
        for registration in registrations {
            check_cancel(cancel)?;
            validate_seal(&snapshot, &registration.seal)?;
        }
        if self.registrations.starts_with(registrations) {
            self.verified_sequence = (before == after).then_some(before);
            self.warned_live_fallback = false;
            return Ok(self.serial);
        }
        if self.locator.is_none() {
            self.locator = Some(ScratchSqlite::open(root, CACHE_KIB, SCHEMA_SQL)?);
        }
        let reset = !registrations.starts_with(&self.registrations);
        let start = if reset { 0 } else { self.registrations.len() };
        let mut slot_bases = if reset {
            Vec::new()
        } else {
            self.slot_bases.clone()
        };
        let mut next_id = if reset { 0 } else { self.next_record_id };
        let tx = self
            .locator
            .as_mut()
            .expect("initialized archive locator")
            .connection
            .transaction()?;
        if reset {
            tx.execute("DELETE FROM locations", [])?;
            tx.execute("DELETE FROM records", [])?;
        }
        for (slot, registration) in registrations.iter().enumerate().skip(start) {
            index_archive(
                &tx,
                &snapshot,
                registration,
                slot,
                &mut slot_bases,
                &mut next_id,
                cancel,
            )?;
        }
        check_cancel(cancel)?;
        tx.commit()?;
        if reset {
            self.serial = self
                .serial
                .checked_add(1)
                .ok_or(Error::Limit("archive lookup history"))?;
            self.last_record = None;
        }
        self.slot_bases = slot_bases;
        self.next_record_id = next_id;
        self.verified_sequence = (before == after).then_some(before);
        self.warned_live_fallback = false;
        self.registrations = registrations.to_vec();
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveExactLocator",
            reused_archives = start, indexed_archives = registrations.len() - start,
            "prepared exact archive locations");
        Ok(self.serial)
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
                "SELECT archive,ordinal FROM locations WHERE family=?1 AND id=?2 AND archive<?3 ORDER BY archive,ordinal LIMIT 1",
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
        if self.verified_sequence == Some(store.database().visible_sequence()) {
            return self.read_cached_record(slot, index, id, ordinal);
        }
        if !self.warned_live_fallback {
            self.warned_live_fallback = true;
            tracing::warn!(
                target: "meow_import_postprocess",
                expected_sequence = ?self.verified_sequence,
                visible_sequence = store.database().visible_sequence(),
                "PreparedIndex falling back to live Fjall verification"
            );
        }
        let seal = &self.registrations[slot].seal;
        let mut slot_view = view.borrow_mut();
        let view = slot_view.get_or_insert_with(|| ReadView::new(store));
        view.check_seal(store, seal)?;
        let key = index_key(&seal.storage_key, index, id, Some(ordinal))?;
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

    fn read_cached_raw_bytes(&self, slot: usize, ordinal: u64) -> Result<Vec<u8>> {
        let base = self
            .slot_bases
            .get(slot)
            .copied()
            .ok_or(Error::Conflict("archive cached record slot"))?;
        let offset = i64::try_from(ordinal).map_err(|_| Error::Invalid("archive ordinal"))?;
        let row_id = base
            .checked_add(offset)
            .ok_or(Error::Limit("archive lookup record count"))?;
        let compressed: Vec<u8> = self
            .locator
            .as_ref()
            .expect("prepared archive locator")
            .connection
            .prepare_cached("SELECT bytes FROM records WHERE id=?1")?
            .query_row(params![row_id], |row| row.get(0))
            .optional()?
            .ok_or(Error::Conflict("archive cached record"))?;
        lz4_flex::decompress_size_prepended(&compressed)
            .map_err(|_| Error::Conflict("archive cached record"))
    }

    fn read_cached_record(
        &mut self,
        slot: usize,
        index: Index,
        id: &str,
        ordinal: u64,
    ) -> Result<NativeRecord> {
        if let Some((cached_slot, cached_ordinal, cached)) = &self.last_record {
            if *cached_slot == slot && *cached_ordinal == ordinal {
                if !super::super::matches_index(cached, index, id)? {
                    return Err(Error::Conflict("archive index identity"));
                }
                return Ok(cached.clone());
            }
        }
        let bytes = self.read_cached_raw_bytes(slot, ordinal)?;
        let seal = &self.registrations[slot].seal;
        let record = super::super::scan::decode_record(seal, &bytes)?;
        if !super::super::matches_index(&record, index, id)? {
            return Err(Error::Conflict("archive index identity"));
        }
        self.last_record = Some((slot, ordinal, record.clone()));
        Ok(record)
    }
}

fn index_archive(
    tx: &Transaction<'_>,
    snapshot: &SourceReadSnapshot,
    registration: &Registration,
    slot: usize,
    slot_bases: &mut Vec<i64>,
    next_id: &mut i64,
    cancel: &AtomicBool,
) -> Result<()> {
    let seal = &registration.seal;
    let mut count = 0u64;
    let mut insert =
        tx.prepare_cached("INSERT INTO locations(family,id,archive,ordinal) VALUES(?1,?2,?3,?4)")?;
    let digest = scan::index_digest_visit(snapshot, &seal.storage_key, |name, key, value| {
        check_cancel(cancel)?;
        if name != "lineage.merkle.v1" {
            let id = history::history_id(name, &seal.storage_key, seal.count, key, value)?;
            let ordinal = u64::from_be_bytes(
                value
                    .try_into()
                    .map_err(|_| Error::Conflict("archive index ordinal"))?,
            );
            if let Some(code) = family_name_code(name) {
                insert.execute(params![code, id, slot, ordinal])?;
            }
            if name == family(Index::Version) {
                count = count
                    .checked_add(1)
                    .ok_or(Error::Limit("archive version count"))?;
            }
        }
        Ok(())
    })?;
    if digest != seal.index_digest || count != seal.count {
        return Err(Error::Conflict("archive lookup index"));
    }
    let base = *next_id;
    slot_bases.push(base);
    let mut insert_record = tx.prepare_cached("INSERT INTO records(id,bytes) VALUES(?1,?2)")?;
    scan::verify_record_bytes_with_ordinal(snapshot, seal, |ordinal, bytes| {
        check_cancel(cancel)?;
        let offset = i64::try_from(ordinal).map_err(|_| Error::Invalid("archive ordinal"))?;
        let row_id = base
            .checked_add(offset)
            .ok_or(Error::Limit("archive lookup record count"))?;
        let compressed = lz4_flex::compress_prepend_size(bytes);
        insert_record.execute(params![row_id, compressed.as_slice()])?;
        Ok(())
    })?;
    let added =
        i64::try_from(seal.count).map_err(|_| Error::Limit("archive lookup record count"))?;
    *next_id = base
        .checked_add(added)
        .ok_or(Error::Limit("archive lookup record count"))?;
    Ok(())
}
