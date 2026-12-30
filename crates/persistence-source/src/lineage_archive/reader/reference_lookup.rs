mod locator;
mod record_refs;

use self::locator::{check_cancel, GenerationInterner, Locator};
use super::{
    super::{family, history, scan},
    registration::VerifiedRegistration,
    validate_seal,
    verified_cache::VerifiedIndexCache,
    ArchiveSeal, Error, Index, Registration, Result, SourceReadSnapshot,
};
use domain::{
    evidence_lineage::{EvidenceKind, GenerationRef},
    structure::SourceRevisionRef,
    FileEntryId,
};
use persistence_fjall::SourceStore;
use persistence_sqlite::repositories::{
    HistoricalFileReference, HistoricalReferenceKeys, HistoricalReferenceLookup,
};
use rusqlite::{params, Transaction};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::Path,
    rc::Rc,
    sync::atomic::AtomicBool,
};

type ScopeKey = (String, String, u64);
const VERIFIED_SPILL_BYTES: u64 = 512 * 1024 * 1024;
const VERIFIED_SPILL_COUNT: usize = 12;

fn scope_key(scope: &SourceRevisionRef) -> ScopeKey {
    (
        scope.case_id.clone(),
        scope.source_id.clone(),
        scope.revision,
    )
}

#[derive(Default)]
pub(super) struct ReferenceHistory {
    meta_epoch: u64,
    locator: Option<Locator>,
    scopes: HashMap<ScopeKey, Scope>,
    keys: Rc<HistoricalReferenceKeys>,
    next_serial: u64,
    recent: VecDeque<(ArchiveSeal, VerifiedRegistration)>,
}

struct Scope {
    slot: usize,
    serial: u64,
    registrations: Vec<Registration>,
}

/// A fresh reader owns the scratch index. Reuse only a fully verified prefix
/// of the exact append-only registrations; any changed seal rebuilds that scope.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare(
    history: &Rc<RefCell<ReferenceHistory>>,
    root: &Path,
    store: &SourceStore,
    verified: &VerifiedIndexCache,
    scope: &SourceRevisionRef,
    registrations: &[Registration],
    cancel: &AtomicBool,
) -> Result<(Rc<HistoricalReferenceKeys>, Box<HistoricalReferenceLookup>)> {
    check_cancel(cancel)?;
    let key = scope_key(scope);
    if registrations.is_empty() {
        return Ok((
            Rc::clone(&history.borrow().keys),
            Box::new(|_| Ok(HashMap::new())),
        ));
    }
    let (stable_epoch, snapshot) = store.database().read_meta_snapshot();
    let (slot, serial, keys) = history.borrow_mut().update(
        root,
        &snapshot,
        stable_epoch,
        verified,
        scope,
        registrations,
        cancel,
    )?;
    let history = Rc::clone(history);
    Ok((
        keys,
        Box::new(move |id| history.borrow().lookup(&key, slot, serial, id)),
    ))
}

impl ReferenceHistory {
    fn use_epoch(&mut self, epoch: u64) {
        if self.meta_epoch != epoch {
            *self = Self {
                meta_epoch: epoch,
                next_serial: self.next_serial,
                ..Self::default()
            };
        }
    }

    pub(super) fn remember_verified(
        &mut self,
        epoch: u64,
        seal: &ArchiveSeal,
        spill: &VerifiedRegistration,
    ) {
        self.use_epoch(epoch);
        if spill.bytes > VERIFIED_SPILL_BYTES {
            return;
        }
        self.recent.retain(|(prior, _)| prior != seal);
        while self.recent.len() >= VERIFIED_SPILL_COUNT
            || self
                .recent
                .iter()
                .map(|(_, spill)| spill.bytes)
                .sum::<u64>()
                + spill.bytes
                > VERIFIED_SPILL_BYTES
        {
            self.recent.pop_front();
        }
        self.recent.push_back((seal.clone(), spill.clone()));
    }

    #[allow(clippy::too_many_arguments)]
    fn update(
        &mut self,
        root: &Path,
        snapshot: &SourceReadSnapshot,
        stable_epoch: u64,
        verified: &VerifiedIndexCache,
        scope: &SourceRevisionRef,
        registrations: &[Registration],
        cancel: &AtomicBool,
    ) -> Result<(usize, u64, Rc<HistoricalReferenceKeys>)> {
        self.use_epoch(stable_epoch);
        let key = scope_key(scope);
        let old = self.scopes.get(&key);
        let prefix = old
            .filter(|entry| registrations.starts_with(&entry.registrations))
            .map_or(0, |entry| entry.registrations.len());
        validate_scope_registrations(snapshot, scope, registrations, cancel)?;
        if prefix == registrations.len() {
            let entry = old.expect("verified prefix");
            trace_update(prefix, 0, 0);
            return Ok((entry.slot, entry.serial, Rc::clone(&self.keys)));
        }
        let slot = old.map_or(self.scopes.len(), |entry| entry.slot);
        let reset_scope = prefix == 0 && old.is_some();
        let mut keys = (*self.keys).clone();
        let serial = self
            .next_serial
            .checked_add(1)
            .ok_or(Error::Limit("archive history version"))?;
        if self.locator.is_none() {
            self.locator = Some(Locator::open(root)?);
        }
        let locator = self.locator.as_mut().expect("initialized locator");
        let (replayed, inserted_generations) = {
            let tx = locator.scratch.connection.transaction()?;
            if reset_scope {
                tx.execute("DELETE FROM locations WHERE scope=?1", [slot])?;
            }
            let result = index_suffix(
                &tx,
                snapshot,
                stable_epoch,
                verified,
                scope,
                slot,
                &registrations[prefix..],
                &mut keys,
                cancel,
                &self.recent,
            )?;
            check_cancel(cancel)?;
            tx.commit()?;
            result
        };
        locator.generations.extend(inserted_generations);
        self.recent.retain(|(seal, _)| {
            !registrations
                .iter()
                .any(|registered| &registered.seal == seal)
        });
        self.next_serial = serial;
        self.keys = Rc::new(keys);
        self.scopes.insert(
            key,
            Scope {
                slot,
                serial,
                registrations: registrations.to_vec(),
            },
        );
        trace_update(prefix, registrations.len() - prefix - replayed, replayed);
        Ok((slot, serial, Rc::clone(&self.keys)))
    }

    fn lookup(
        &self,
        scope: &ScopeKey,
        slot: usize,
        serial: u64,
        ids: &[String],
    ) -> Result<HashMap<String, HistoricalFileReference>> {
        if !self
            .scopes
            .get(scope)
            .is_some_and(|entry| entry.slot == slot && entry.serial == serial)
        {
            return Err(Error::Conflict("archive reference view changed"));
        }
        const WIDTH: usize = 256;
        static SQL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        let locator = self.locator.as_ref().expect("verified locator");
        let mut out = HashMap::new();
        if ids.is_empty() {
            return Ok(out);
        }
        let mut statement = locator
            .scratch
            .connection
            .prepare_cached(SQL.get_or_init(|| {
                format!(
                    "WITH wanted(id) AS (VALUES {})
                 SELECT locations.id, locations.gen_id, locations.file_entry_id
                 FROM wanted CROSS JOIN locations ON locations.scope=?1 AND locations.id=wanted.id",
                    (2..=WIDTH + 1)
                        .map(|i| format!("(?{i})"))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            }))?;
        for chunk in ids.chunks(WIDTH) {
            let params = chunk
                .iter()
                .map(|id| Some(id.as_str()))
                .chain(std::iter::repeat_n(None, WIDTH - chunk.len()))
                .collect::<Vec<_>>();
            let bindings = std::iter::once(&slot as &dyn rusqlite::ToSql)
                .chain(params.iter().map(|id| id as &dyn rusqlite::ToSql));
            let mut rows = statement.query(rusqlite::params_from_iter(bindings))?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let gen_id: Option<i64> = row.get(1)?;
                let file_entry_id: Option<String> = row.get(2)?;
                let (Some(gen_id), Some(file_entry_id)) = (gen_id, file_entry_id) else {
                    return Err(Error::Conflict("archive reference identity"));
                };
                let generation = locator
                    .generations
                    .get(&gen_id)
                    .ok_or(Error::Conflict("archive reference identity"))?;
                if generation.source_revision().case_id != scope.0 {
                    return Err(Error::Conflict("archive reference identity"));
                }
                out.insert(
                    id,
                    HistoricalFileReference {
                        generation: generation.clone(),
                        file_entry_id: FileEntryId(file_entry_id),
                    },
                );
            }
        }
        Ok(out)
    }
}

fn validate_scope_registrations(
    snapshot: &SourceReadSnapshot,
    scope: &SourceRevisionRef,
    registrations: &[Registration],
    cancel: &AtomicBool,
) -> Result<()> {
    if registrations
        .windows(2)
        .any(|pair| pair[0].sequence >= pair[1].sequence)
    {
        return Err(Error::Conflict("archive registration order"));
    }
    for registration in registrations {
        check_cancel(cancel)?;
        let seal = &registration.seal;
        if seal.source_id != scope.source_id || seal.revision != scope.revision {
            return Err(Error::Conflict("archive reference scope"));
        }
        // Rebind cached witnesses to the exact seal visible in this read view.
        validate_seal(snapshot, seal)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn index_suffix(
    tx: &Transaction<'_>,
    snapshot: &SourceReadSnapshot,
    stable_epoch: u64,
    verified: &VerifiedIndexCache,
    scope: &SourceRevisionRef,
    slot: usize,
    registrations: &[Registration],
    keys: &mut HistoricalReferenceKeys,
    cancel: &AtomicBool,
    recent: &VecDeque<(ArchiveSeal, VerifiedRegistration)>,
) -> Result<(usize, Vec<(i64, GenerationRef)>)> {
    // Within each archive the first ordinal wins. A later registration
    // replaces it, irrespective of the archive kind.
    let mut insert = tx.prepare(
        "INSERT INTO locations(scope,id,archive,ordinal) VALUES(?1,?2,?3,?4)
         ON CONFLICT(scope,id) DO UPDATE
         SET archive=excluded.archive,ordinal=excluded.ordinal,gen_id=NULL,file_entry_id=NULL
         WHERE locations.archive<excluded.archive",
    )?;
    let mut attach = tx.prepare(
        "UPDATE locations SET gen_id=?1,file_entry_id=?2
         WHERE scope=?3 AND id=?4 AND archive=?5 AND ordinal=?6 AND gen_id IS NULL",
    )?;
    let mut interner = GenerationInterner::default();
    let mut replayed = 0;
    for registration in registrations {
        let seal = &registration.seal;
        scan_reference_entries(
            &mut insert,
            snapshot,
            stable_epoch,
            verified,
            scope,
            slot,
            registration,
            keys,
            cancel,
        )?;
        let cached = recent
            .iter()
            .find(|(cached, _)| cached == seal)
            .map(|(_, spill)| spill);
        if attach_registration_refs(
            tx,
            &mut attach,
            &mut interner,
            snapshot,
            scope,
            slot,
            registration,
            cached,
            cancel,
        )? {
            replayed += 1;
        }
    }
    Ok((replayed, interner.inserted))
}

#[allow(clippy::too_many_arguments)]
fn scan_reference_entries(
    insert: &mut rusqlite::Statement<'_>,
    snapshot: &SourceReadSnapshot,
    stable_epoch: u64,
    verified: &VerifiedIndexCache,
    scope: &SourceRevisionRef,
    slot: usize,
    registration: &Registration,
    keys: &mut HistoricalReferenceKeys,
    cancel: &AtomicBool,
) -> Result<()> {
    let seal = &registration.seal;
    let mut prev_id = String::new();
    let ref_family = family(Index::Reference);
    let head_family = family(Index::Head);
    let ver_family = family(Index::Version);
    let mut record_ref = |key: &[u8], value: &[u8]| -> Result<()> {
        let id = history::history_id(ref_family, &seal.storage_key, seal.count, key, value)?;
        if id != prev_id {
            let ordinal = u64::from_be_bytes(
                value
                    .try_into()
                    .map_err(|_| Error::Invalid("archive reference ordinal"))?,
            );
            keys.remember(scope, &id);
            insert.execute(params![slot, id, registration.sequence, ordinal])?;
            prev_id = id;
        }
        Ok(())
    };
    if verified.contains(stable_epoch, &seal.storage_key) {
        scan::visit_family(snapshot, ref_family, &seal.storage_key, |key, value| {
            check_cancel(cancel)?;
            record_ref(key, value)
        })?;
        return Ok(());
    }
    let mut counts = [0u64; 2];
    let mut counts_valid = true;
    let digest = scan::index_digest_visit(snapshot, &seal.storage_key, |name, key, value| {
        check_cancel(cancel)?;
        if name == ref_family {
            record_ref(key, value)?;
        } else if name == head_family || name == ver_family {
            let idx = usize::from(name == ver_family);
            counts[idx] += 1;
            if counts[idx] > seal.count
                || history::history_id(name, &seal.storage_key, seal.count, key, value).is_err()
            {
                counts_valid = false;
            }
        }
        Ok(())
    })?;
    if digest != seal.index_digest {
        return Err(Error::Conflict("archive indexes"));
    }
    if counts_valid && counts == [seal.count; 2] {
        verified.record(stable_epoch, &seal.storage_key);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn attach_registration_refs(
    tx: &Transaction<'_>,
    attach: &mut rusqlite::Statement<'_>,
    interner: &mut GenerationInterner,
    snapshot: &SourceReadSnapshot,
    scope: &SourceRevisionRef,
    slot: usize,
    registration: &Registration,
    cached: Option<&VerifiedRegistration>,
    cancel: &AtomicBool,
) -> Result<bool> {
    let mut attach_reference =
        |ordinal: u64, id: &str, generation: &GenerationRef, file_entry_id: &str| {
            let gen_id = interner.intern(tx, generation)?;
            attach.execute(params![
                gen_id,
                file_entry_id,
                slot,
                id,
                registration.sequence,
                ordinal
            ])?;
            Ok::<_, Error>(())
        };
    let mut ordinal = 0u64;
    if let Some(spill) = cached {
        spill.visit_history(&mut |rows| {
            for row in rows {
                check_cancel(cancel)?;
                ordinal += 1;
                for reference in std::iter::once(row.subject)
                    .chain(row.fixed_inputs)
                    .chain(std::iter::once(row.execution_subject))
                {
                    if reference.kind() == EvidenceKind::File
                        && reference.case_id() == scope.case_id
                    {
                        attach_reference(
                            ordinal,
                            &reference.canonical_id()?,
                            reference.generation().expect("file generation"),
                            reference.local_id().expect("file id"),
                        )?;
                    }
                }
            }
            Ok(())
        })?;
        return Ok(true);
    }
    scan::verify_record_bytes(snapshot, &registration.seal, |bytes| {
        check_cancel(cancel)?;
        ordinal += 1;
        record_refs::visit_file_references(
            &registration.seal,
            scope,
            bytes,
            &mut |id, generation, file_entry_id| {
                attach_reference(ordinal, id, generation, file_entry_id)
            },
        )
    })?;
    Ok(false)
}

fn trace_update(reused_archives: usize, scanned_archives: usize, replayed_archives: usize) {
    tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveReferenceHistory",
        reused_archives, scanned_archives, replayed_archives, "prepared historical file reference locator");
}

#[cfg(test)]
#[path = "../../../tests/unit/lineage_archive_reference_lookup.rs"]
mod tests;
