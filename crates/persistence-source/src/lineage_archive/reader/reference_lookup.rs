use super::{
    super::{family, history, scan},
    registration::VerifiedRegistration,
    validate_seal, ArchiveSeal, Error, Index, Registration, Result, SourceReadSnapshot,
};
use domain::{
    evidence_lineage::{EvidenceKind, EvidenceRef},
    structure::SourceRevisionRef,
};
use persistence_sqlite::{
    repositories::{HistoricalReferenceKeys, HistoricalReferenceLookup},
    DbError,
};
use rusqlite::{params, Connection, Transaction};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::Path,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};

type ScopeKey = (String, String, u64);
const VERIFIED_SPILL_BYTES: u64 = 256 * 1024 * 1024;
const VERIFIED_SPILL_COUNT: usize = 4;

fn scope_key(scope: &SourceRevisionRef) -> ScopeKey {
    (
        scope.case_id.clone(),
        scope.source_id.clone(),
        scope.revision,
    )
}

#[derive(Default)]
pub(super) struct ReferenceHistory {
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

struct Locator {
    connection: Connection,
    _path: tempfile::TempPath,
}

impl Locator {
    fn open(root: &Path) -> Result<Self> {
        let path = tempfile::NamedTempFile::new_in(root)
            .map_err(DbError::Io)?
            .into_temp_path();
        let connection = Connection::open(&path)?;
        connection.execute_batch(
            "PRAGMA cache_size=-2048;
             CREATE TABLE locations(scope INTEGER NOT NULL,id TEXT NOT NULL,
                 archive INTEGER NOT NULL, ordinal INTEGER NOT NULL, body BLOB,
                 PRIMARY KEY(scope,id)) WITHOUT ROWID;",
        )?;
        Ok(Self {
            connection,
            _path: path,
        })
    }
}

/// A fresh reader owns the scratch index. Reuse only a fully verified prefix
/// of the exact append-only registrations; any changed seal rebuilds that scope.
pub(super) fn prepare(
    history: &Rc<RefCell<ReferenceHistory>>,
    root: &Path,
    snapshot: SourceReadSnapshot,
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
    let (slot, serial, keys) =
        history
            .borrow_mut()
            .update(root, &snapshot, scope, registrations, cancel)?;
    let history = Rc::clone(history);
    Ok((
        keys,
        Box::new(move |id| history.borrow().lookup(&key, slot, serial, id)),
    ))
}

impl ReferenceHistory {
    pub(super) fn remember_verified(&mut self, seal: &ArchiveSeal, spill: &VerifiedRegistration) {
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

    fn update(
        &mut self,
        root: &Path,
        snapshot: &SourceReadSnapshot,
        scope: &SourceRevisionRef,
        registrations: &[Registration],
        cancel: &AtomicBool,
    ) -> Result<(usize, u64, Rc<HistoricalReferenceKeys>)> {
        let key = scope_key(scope);
        let old = self.scopes.get(&key);
        let prefix = old
            .filter(|entry| registrations.starts_with(&entry.registrations))
            .map_or(0, |entry| entry.registrations.len());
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
        if prefix == registrations.len() {
            let entry = old.expect("verified prefix");
            trace_update(prefix, 0, 0);
            return Ok((entry.slot, entry.serial, Rc::clone(&self.keys)));
        }
        let slot = old.map_or(self.scopes.len(), |entry| entry.slot);
        let mut keys = (*self.keys).clone();
        let serial = self
            .next_serial
            .checked_add(1)
            .ok_or(Error::Limit("archive history version"))?;
        if self.locator.is_none() {
            self.locator = Some(Locator::open(root)?);
        }
        let tx = self
            .locator
            .as_mut()
            .expect("initialized locator")
            .connection
            .transaction()?;
        if prefix == 0 && old.is_some() {
            tx.execute("DELETE FROM locations WHERE scope=?1", [slot])?;
        }
        let replayed = index_suffix(
            &tx,
            snapshot,
            scope,
            slot,
            &registrations[prefix..],
            &mut keys,
            cancel,
            &self.recent,
        )?;
        check_cancel(cancel)?;
        tx.commit()?;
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
    ) -> Result<HashMap<String, EvidenceRef>> {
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
        let mut statement = locator.connection.prepare_cached(SQL.get_or_init(|| {
            format!("WITH wanted(id) AS (VALUES {})
                     SELECT locations.id, locations.body
                     FROM wanted CROSS JOIN locations ON locations.scope=?1 AND locations.id=wanted.id",
                (2..=WIDTH + 1).map(|i| format!("(?{i})")).collect::<Vec<_>>().join(","))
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
                let body: Option<Vec<u8>> = row.get(1)?;
                let body = body.ok_or(Error::Conflict("archive reference identity"))?;
                let reference: EvidenceRef = serde_json::from_slice(&body)?;
                if reference.kind() != EvidenceKind::File
                    || reference.case_id() != scope.0
                    || reference.canonical_id()? != id
                {
                    return Err(Error::Conflict("archive reference identity"));
                }
                out.insert(id, reference);
            }
        }
        Ok(out)
    }
}

#[allow(clippy::too_many_arguments)]
fn index_suffix(
    tx: &Transaction<'_>,
    snapshot: &SourceReadSnapshot,
    scope: &SourceRevisionRef,
    slot: usize,
    registrations: &[Registration],
    keys: &mut HistoricalReferenceKeys,
    cancel: &AtomicBool,
    recent: &VecDeque<(ArchiveSeal, VerifiedRegistration)>,
) -> Result<usize> {
    // Within each archive the first ordinal wins. A later registration
    // replaces it, irrespective of the archive kind.
    let mut insert = tx.prepare(
        "INSERT INTO locations(scope,id,archive,ordinal) VALUES(?1,?2,?3,?4)
         ON CONFLICT(scope,id) DO UPDATE SET archive=excluded.archive,ordinal=excluded.ordinal,body=NULL
         WHERE locations.archive<excluded.archive",
    )?;
    let mut attach = tx.prepare(
        "UPDATE locations SET body=?1
         WHERE scope=?2 AND id=?3 AND archive=?4 AND ordinal=?5 AND body IS NULL",
    )?;
    let mut replayed = 0;
    for registration in registrations {
        let seal = &registration.seal;
        let digest = scan::index_digest_visit(snapshot, &seal.storage_key, |name, key, value| {
            check_cancel(cancel)?;
            if name == family(Index::Reference) {
                let id = history::history_id(name, &seal.storage_key, seal.count, key, value)?;
                let ordinal = u64::from_be_bytes(
                    value
                        .try_into()
                        .map_err(|_| Error::Invalid("archive reference ordinal"))?,
                );
                keys.remember(scope, &id);
                insert.execute(params![slot, id, registration.sequence, ordinal])?;
            }
            Ok(())
        })?;
        if digest != seal.index_digest {
            return Err(Error::Conflict("archive indexes"));
        }
        let mut attach_reference = |ordinal, reference: &EvidenceRef| -> Result<()> {
            if reference.kind() == EvidenceKind::File && reference.case_id() == scope.case_id {
                attach.execute(params![
                    serde_json::to_vec(reference)?,
                    slot,
                    reference.canonical_id()?,
                    registration.sequence,
                    ordinal
                ])?;
            }
            Ok(())
        };
        let mut ordinal = 0u64;
        // The spill was checked against this exact seal and is only eligible
        // once the seal is present in the committed registrations.
        if let Some((_, spill)) = recent.iter().find(|(cached, _)| cached == seal) {
            spill.visit_history(&mut |rows| {
                for row in rows {
                    check_cancel(cancel)?;
                    ordinal += 1;
                    for reference in std::iter::once(row.subject)
                        .chain(row.fixed_inputs)
                        .chain(std::iter::once(row.execution_subject))
                    {
                        attach_reference(ordinal, reference)?;
                    }
                }
                Ok(())
            })?;
            replayed += 1;
        } else {
            scan::verify_record_bytes(snapshot, seal, |bytes| {
                check_cancel(cancel)?;
                ordinal += 1;
                let record = scan::decode_record(seal, bytes)?;
                for reference in record.references() {
                    attach_reference(ordinal, reference)?;
                }
                Ok(())
            })?;
        }
    }
    Ok(replayed)
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Database(DbError::ReadCancelled))
    } else {
        Ok(())
    }
}

fn trace_update(reused_archives: usize, scanned_archives: usize, replayed_archives: usize) {
    tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveReferenceHistory",
        reused_archives, scanned_archives, replayed_archives, "prepared historical file reference locator");
}
