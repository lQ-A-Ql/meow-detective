use super::{
    super::{family, history, scan},
    validate_seal, Error, Index, Registration, Result, SourceReadSnapshot,
};
use domain::evidence_lineage::{EvidenceKind, EvidenceRef};
use persistence_sqlite::{repositories::HistoricalReferenceLookup, DbError};
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

struct Locator {
    connection: Connection,
    _path: tempfile::TempPath,
}

/// Match the historical index order and verify each archive once. The scratch
/// table is file-backed with a bounded page cache and never acts as authority.
pub(super) fn prepare(
    root: &Path,
    snapshot: SourceReadSnapshot,
    case: &str,
    registrations: &[Registration],
    cancel: &AtomicBool,
    visit: &mut dyn FnMut(&str),
) -> Result<Box<HistoricalReferenceLookup>> {
    if registrations.is_empty() {
        return Ok(Box::new(|_| Ok(None)));
    }
    let path = tempfile::NamedTempFile::new_in(root)
        .map_err(DbError::Io)?
        .into_temp_path();
    let mut locator = Locator {
        connection: Connection::open(&path)?,
        _path: path,
    };
    locator.connection.execute_batch(
        "PRAGMA cache_size=-2048;
         CREATE TABLE locations(id TEXT PRIMARY KEY, archive INTEGER NOT NULL,
                                ordinal INTEGER NOT NULL, body BLOB) WITHOUT ROWID;",
    )?;
    let check = || {
        if cancel.load(Ordering::Acquire) {
            Err(Error::Database(DbError::ReadCancelled))
        } else {
            Ok(())
        }
    };
    let tx = locator.connection.transaction()?;
    {
        let mut insert =
            tx.prepare("INSERT OR IGNORE INTO locations(id,archive,ordinal) VALUES(?1,?2,?3)")?;
        let mut attach = tx.prepare(
            "UPDATE locations SET body=?1
            WHERE id=?2 AND archive=?3 AND ordinal=?4 AND body IS NULL",
        )?;
        // Preserve newest registration / first indexed ordinal precedence.
        for (archive, registration) in registrations.iter().enumerate().rev() {
            check()?;
            let seal = &registration.seal;
            validate_seal(&snapshot, seal)?;
            let digest =
                scan::index_digest_visit(&snapshot, &seal.storage_key, |name, key, value| {
                    check()?;
                    if name == family(Index::Reference) {
                        let id =
                            history::history_id(name, &seal.storage_key, seal.count, key, value)?;
                        let ordinal = u64::from_be_bytes(
                            value
                                .try_into()
                                .map_err(|_| Error::Invalid("archive reference ordinal"))?,
                        );
                        visit(&id);
                        insert.execute(params![id, archive, ordinal])?;
                    }
                    Ok(())
                })?;
            if digest != seal.index_digest {
                return Err(Error::Conflict("archive indexes"));
            }

            // Verify the full ordinal sequence and recompute the same sealed root
            // from the pinned record bytes. A staged body cannot escape before
            // this and the index digest check succeed for every archive.
            let mut ordinal = 0u64;
            scan::verify_record_bytes(&snapshot, seal, |bytes| {
                check()?;
                ordinal += 1;
                let record = scan::decode_record(seal, bytes)?;
                for reference in record.references().filter(|reference| {
                    reference.kind() == EvidenceKind::File && reference.case_id() == case
                }) {
                    attach.execute(params![
                        serde_json::to_vec(reference)?,
                        reference.canonical_id()?,
                        archive,
                        ordinal
                    ])?;
                }
                Ok(())
            })?;
        }
    }
    tx.commit()?;
    let case = case.to_owned();
    Ok(Box::new(move |id| {
        let locator = &locator; // Close SQLite before removing the scratch file.
        let row = locator
            .connection
            .prepare_cached("SELECT body FROM locations WHERE id=?1")?
            .query_row([id], |row| row.get::<_, Option<Vec<u8>>>(0))
            .optional()?;
        let Some(body) = row else {
            return Ok(None);
        };
        let body = body.ok_or(Error::Conflict("archive reference identity"))?;
        let reference: EvidenceRef = serde_json::from_slice(&body)?;
        if reference.kind() != EvidenceKind::File
            || reference.case_id() != case
            || reference.canonical_id()? != id
        {
            return Err(Error::Conflict("archive reference identity"));
        }
        Ok(Some(reference))
    }))
}
