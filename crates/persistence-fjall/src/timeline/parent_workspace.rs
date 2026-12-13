use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{object_index_key, record_key, TimelineRecord};
use crate::{FjallStorageError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimelineParentKind {
    File,
    Artifact,
    SourceRevision,
}

#[derive(Serialize, Deserialize)]
pub(super) struct ParentWitness {
    pub kind: TimelineParentKind,
    pub index_key: Vec<u8>,
}

pub struct TimelineParentMembership {
    rows: fjall::Iter,
    _keyspace: fjall::Keyspace,
    _database: fjall::Database,
    _directory: tempfile::TempDir,
    source: String,
    indexed: u64,
    consumed: u64,
}

pub(super) struct ParentWorkspace {
    keyspace: fjall::Keyspace,
    database: fjall::Database,
    directory: tempfile::TempDir,
    indexed: u64,
}

impl ParentWorkspace {
    pub fn create(parent: &Path) -> Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix(".timeline-parents-")
            .tempdir_in(parent)?;
        let database = fjall::Database::builder(directory.path())
            .cache_size(1024 * 1024)
            .worker_threads(1)
            .max_cached_files(Some(10))
            .max_journaling_size(64 * 1024 * 1024)
            .manual_journal_persist(true)
            .temporary(true)
            .open()?;
        let keyspace = database.keyspace("parents", || {
            fjall::KeyspaceCreateOptions::default().max_memtable_size(1024 * 1024)
        })?;
        Ok(Self {
            keyspace,
            database,
            directory,
            indexed: 0,
        })
    }

    pub fn append(&mut self, entries: Vec<(Vec<u8>, ParentWitness)>) -> Result<()> {
        let mut batch = self.database.batch().durability(None);
        for (key, witness) in &entries {
            let value = postcard::to_stdvec(witness)
                .map_err(|error| FjallStorageError::Serialization(error.to_string()))?;
            batch.insert(&self.keyspace, key.as_slice(), value.as_slice());
        }
        batch.commit()?;
        if self.database.write_buffer_size() >= 2 * 1024 * 1024 {
            self.keyspace.rotate_memtable_and_wait()?;
        }
        self.indexed += entries.len() as u64;
        Ok(())
    }

    pub fn finish(self, source: &str) -> TimelineParentMembership {
        TimelineParentMembership {
            rows: self.keyspace.iter(),
            _keyspace: self.keyspace,
            _database: self.database,
            _directory: self.directory,
            source: source.into(),
            indexed: self.indexed,
            consumed: 0,
        }
    }
}

impl TimelineParentMembership {
    pub fn require(&mut self, record: &TimelineRecord) -> Result<TimelineParentKind> {
        let (key, value) = self
            .rows
            .next()
            .ok_or(FjallStorageError::TimelineIndexCorrupt)?
            .into_inner()?;
        let witness: ParentWitness = postcard::from_bytes(&value)
            .map_err(|error| FjallStorageError::Deserialization(error.to_string()))?;
        if record.data_source_id != self.source
            || &*key != record_key(&self.source, &record.id)?.as_slice()
            || witness.index_key != object_index_key(record)?
        {
            return Err(FjallStorageError::TimelineIndexCorrupt);
        }
        self.consumed += 1;
        Ok(witness.kind)
    }

    pub fn finish(mut self) -> Result<()> {
        if self.consumed != self.indexed
            || self
                .rows
                .next()
                .map(fjall::Guard::key)
                .transpose()?
                .is_some()
        {
            return Err(FjallStorageError::TimelineIndexCorrupt);
        }
        Ok(())
    }
}
