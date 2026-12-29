use std::path::Path;

use persistence_fjall::SourceReadSnapshot;
use persistence_sqlite::repositories::LineageArchiveRegistration as Registration;
use rusqlite::{params, OptionalExtension};

use super::super::{
    family, reader::scratch::ScratchSqlite, scan, Error, Index, NativeRecord, Result,
};
use super::{history_id, HistoryKeys};

const CACHE_KIB: u32 = 32_768;
const SCHEMA_SQL: &str = "
    CREATE TABLE records(
        id INTEGER PRIMARY KEY,
        bytes BLOB NOT NULL
    );
    CREATE TABLE heads(
        id TEXT NOT NULL,
        seq INTEGER NOT NULL,
        ordinal INTEGER NOT NULL,
        record_id INTEGER NOT NULL,
        PRIMARY KEY(id, seq, ordinal)
    ) WITHOUT ROWID;
    CREATE TABLE versions(
        id TEXT NOT NULL,
        seq INTEGER NOT NULL,
        ordinal INTEGER NOT NULL,
        record_id INTEGER NOT NULL,
        PRIMARY KEY(id, seq, ordinal)
    ) WITHOUT ROWID;
";

pub(super) struct HistoryStore {
    scratch: ScratchSqlite,
    next_record_id: i64,
}

impl HistoryStore {
    pub(super) fn open(root: &Path) -> Result<Self> {
        Ok(Self {
            scratch: ScratchSqlite::open(root, CACHE_KIB, SCHEMA_SQL)?,
            next_record_id: 0,
        })
    }

    pub(super) fn append_archive(
        &mut self,
        snapshot: &SourceReadSnapshot,
        registration: &Registration,
        keys: &mut HistoryKeys,
        check: impl Fn() -> Result<()>,
    ) -> Result<()> {
        let seal = &registration.seal;
        let seq =
            i64::try_from(registration.sequence).map_err(|_| Error::Invalid("archive sequence"))?;
        verify_indexes(snapshot, seal, &check)?;
        let mut next_id = self.next_record_id;
        let tx = self.scratch.connection.transaction()?;
        {
            let mut insert_record =
                tx.prepare_cached("INSERT INTO records(id, bytes) VALUES (?1, ?2)")?;
            let mut insert_head = tx.prepare_cached(
                "INSERT INTO heads(id, seq, ordinal, record_id) VALUES (?1, ?2, ?3, ?4)",
            )?;
            let mut insert_version = tx.prepare_cached(
                "INSERT INTO versions(id, seq, ordinal, record_id) VALUES (?1, ?2, ?3, ?4)",
            )?;
            scan::verify_record_bytes_with_ordinal(snapshot, seal, |ordinal, bytes| {
                check()?;
                let record = scan::decode_record(seal, bytes)?;
                let ord = i64::try_from(ordinal).map_err(|_| Error::Invalid("archive ordinal"))?;
                let record_id = next_id;
                next_id = next_id
                    .checked_add(1)
                    .ok_or(Error::Limit("archive history record count"))?;
                let compressed = lz4_flex::compress_prepend_size(bytes);
                let id = record.version.identity();
                keys.remember(Index::Head, id.logical_key());
                keys.remember(Index::Version, id.version_id());
                insert_record.execute(params![record_id, compressed.as_slice()])?;
                insert_head.execute(params![id.logical_key(), seq, ord, record_id])?;
                insert_version.execute(params![id.version_id(), seq, ord, record_id])?;
                Ok(())
            })?;
        }
        check()?;
        tx.commit()?;
        self.next_record_id = next_id;
        Ok(())
    }

    pub(super) fn lookup(
        &self,
        index: Index,
        id: &str,
        max_sequence: i64,
    ) -> Result<Option<NativeRecord>> {
        let sql = match index {
            Index::Head => {
                "SELECT r.bytes FROM heads h
                 JOIN records r ON r.id = h.record_id
                 WHERE h.id = ?1 AND h.seq <= ?2
                 ORDER BY h.seq DESC, h.ordinal DESC
                 LIMIT 1"
            }
            Index::Version => {
                "SELECT r.bytes FROM versions v
                 JOIN records r ON r.id = v.record_id
                 WHERE v.id = ?1 AND v.seq <= ?2
                 ORDER BY v.seq ASC, v.ordinal ASC
                 LIMIT 1"
            }
            _ => return Err(Error::Invalid("archive history index")),
        };
        let mut stmt = self.scratch.connection.prepare_cached(sql)?;
        let bytes: Option<Vec<u8>> = stmt
            .query_row(params![id, max_sequence], |row| row.get(0))
            .optional()?;
        bytes
            .map(|value| {
                let raw = lz4_flex::decompress_size_prepended(&value)
                    .map_err(|_| Error::Conflict("archive history record"))?;
                serde_json::from_slice(&raw).map_err(Error::from)
            })
            .transpose()
    }
}

pub(super) fn verify_indexes(
    snapshot: &SourceReadSnapshot,
    seal: &persistence_sqlite::repositories::ArchiveSeal,
    check: &impl Fn() -> Result<()>,
) -> Result<()> {
    let mut counts = [0u64; 2];
    let digest = scan::index_digest_visit(snapshot, &seal.storage_key, |name, key, value| {
        check()?;
        let slot = if name == family(Index::Head) {
            0
        } else if name == family(Index::Version) {
            1
        } else {
            return Ok(());
        };
        counts[slot] += 1;
        if counts[slot] > seal.count {
            return Err(Error::Conflict("archive history index count"));
        }
        let _ = history_id(name, &seal.storage_key, seal.count, key, value)?;
        Ok(())
    })?;
    if digest != seal.index_digest || counts != [seal.count; 2] {
        return Err(Error::Conflict("archive history indexes"));
    }
    Ok(())
}
