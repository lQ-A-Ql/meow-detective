use super::super::{Error, Result};
use domain::evidence_lineage::GenerationRef;
use persistence_sqlite::DbError;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::{collections::HashMap, path::Path};

type GenerationKey = (String, String, u64, String);

pub(super) struct Locator {
    pub(super) connection: Connection,
    pub(super) generations: HashMap<i64, GenerationRef>,
    _path: tempfile::TempPath,
}

impl Locator {
    pub(super) fn open(root: &Path) -> Result<Self> {
        let path = tempfile::NamedTempFile::new_in(root)
            .map_err(DbError::Io)?
            .into_temp_path();
        let connection = Connection::open(&path)?;
        connection.execute_batch(
            "PRAGMA page_size=16384;
             PRAGMA locking_mode=EXCLUSIVE;
             PRAGMA journal_mode=MEMORY;
             PRAGMA synchronous=OFF;
             PRAGMA temp_store=MEMORY;
             PRAGMA cache_size=-65536;
             CREATE TABLE generations(
                 gen_id INTEGER PRIMARY KEY,
                 case_id TEXT NOT NULL,
                 source_id TEXT NOT NULL,
                 revision INTEGER NOT NULL,
                 generation TEXT NOT NULL,
                 UNIQUE(case_id, source_id, revision, generation)
             );
             CREATE TABLE locations(
                 scope INTEGER NOT NULL,
                 id TEXT NOT NULL,
                 archive INTEGER NOT NULL,
                 ordinal INTEGER NOT NULL,
                 gen_id INTEGER,
                 file_entry_id TEXT,
                 PRIMARY KEY(scope, id)
             ) WITHOUT ROWID;",
        )?;
        Ok(Self {
            connection,
            generations: HashMap::new(),
            _path: path,
        })
    }
}

#[derive(Default)]
pub(super) struct GenerationInterner {
    last: Option<(GenerationRef, i64)>,
    cache: HashMap<GenerationKey, i64>,
    pub(super) inserted: Vec<(i64, GenerationRef)>,
}

impl GenerationInterner {
    pub(super) fn intern(
        &mut self,
        tx: &Transaction<'_>,
        generation: &GenerationRef,
    ) -> Result<i64> {
        if let Some((last, id)) = &self.last {
            if last == generation {
                return Ok(*id);
            }
        }
        let source = generation.source_revision();
        let key = (
            source.case_id.clone(),
            source.source_id.clone(),
            source.revision,
            generation.generation().to_owned(),
        );
        if let Some(&id) = self.cache.get(&key) {
            self.last = Some((generation.clone(), id));
            return Ok(id);
        }
        let existing: Option<i64> = tx
            .prepare_cached(
                "SELECT gen_id FROM generations
                 WHERE case_id=?1 AND source_id=?2 AND revision=?3 AND generation=?4",
            )?
            .query_row(params![&key.0, &key.1, key.2, &key.3], |row| row.get(0))
            .optional()?;
        let id = match existing {
            Some(id) => id,
            None => {
                tx.prepare_cached(
                    "INSERT INTO generations(case_id,source_id,revision,generation)
                     VALUES(?1,?2,?3,?4)",
                )?
                .execute(params![&key.0, &key.1, key.2, &key.3])?;
                let id = tx.last_insert_rowid();
                self.inserted.push((id, generation.clone()));
                id
            }
        };
        self.cache.insert(key, id);
        self.last = Some((generation.clone(), id));
        Ok(id)
    }
}

pub(super) fn check_cancel(cancel: &std::sync::atomic::AtomicBool) -> Result<()> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        Err(Error::Database(DbError::ReadCancelled))
    } else {
        Ok(())
    }
}
