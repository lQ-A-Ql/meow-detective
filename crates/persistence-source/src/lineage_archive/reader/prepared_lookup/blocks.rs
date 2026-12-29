use super::super::{Error, Result};
use std::collections::VecDeque;

pub(super) const RECORDS_PER_BLOCK: u64 = 32;
const BLOCK_CACHE_LIMIT: usize = 4;

#[derive(Default)]
pub(super) struct BlockBuilder {
    lengths: Vec<u32>,
    payload: Vec<u8>,
}

impl BlockBuilder {
    pub(super) fn is_empty(&self) -> bool {
        self.lengths.is_empty()
    }

    pub(super) fn len(&self) -> u64 {
        self.lengths.len() as u64
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<()> {
        let len = u32::try_from(bytes.len()).map_err(|_| Error::Limit("archive block record"))?;
        self.lengths.push(len);
        self.payload.extend_from_slice(bytes);
        Ok(())
    }

    pub(super) fn finish(&mut self) -> Result<Vec<u8>> {
        let count =
            u32::try_from(self.lengths.len()).map_err(|_| Error::Limit("archive block count"))?;
        let header_bytes = 4usize
            .checked_add(self.lengths.len().saturating_mul(4))
            .ok_or(Error::Limit("archive block header"))?;
        let total = header_bytes
            .checked_add(self.payload.len())
            .ok_or(Error::Limit("archive block size"))?;
        let mut raw = Vec::with_capacity(total);
        raw.extend_from_slice(&count.to_le_bytes());
        for len in self.lengths.drain(..) {
            raw.extend_from_slice(&len.to_le_bytes());
        }
        raw.extend_from_slice(&self.payload);
        self.payload.clear();
        Ok(lz4_flex::compress_prepend_size(&raw))
    }
}

pub(super) fn slice_record(block: &[u8], in_block_idx: usize) -> Result<&[u8]> {
    let header = block
        .get(..4)
        .ok_or(Error::Conflict("archive cached block header"))?;
    let count = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
    if in_block_idx >= count {
        return Err(Error::Conflict("archive cached block index"));
    }
    let table_end = 4usize
        .checked_add(
            count
                .checked_mul(4)
                .ok_or(Error::Conflict("archive cached block table"))?,
        )
        .ok_or(Error::Conflict("archive cached block table"))?;
    if block.len() < table_end {
        return Err(Error::Conflict("archive cached block table"));
    }
    let mut start = table_end;
    for idx in 0..=in_block_idx {
        let pos = 4 + idx * 4;
        let len = u32::from_le_bytes([block[pos], block[pos + 1], block[pos + 2], block[pos + 3]])
            as usize;
        let end = start
            .checked_add(len)
            .ok_or(Error::Conflict("archive cached block bounds"))?;
        if end > block.len() {
            return Err(Error::Conflict("archive cached block bounds"));
        }
        if idx == in_block_idx {
            return Ok(&block[start..end]);
        }
        start = end;
    }
    Err(Error::Conflict("archive cached block index"))
}

#[derive(Default)]
pub(super) struct BlockCache {
    entries: VecDeque<(i64, Vec<u8>)>,
}

impl BlockCache {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(super) fn get_or_load(
        &mut self,
        row_id: i64,
        load: impl FnOnce() -> Result<Vec<u8>>,
    ) -> Result<&[u8]> {
        if let Some(pos) = self.entries.iter().position(|(id, _)| *id == row_id) {
            if pos + 1 != self.entries.len() {
                let entry = self.entries.remove(pos).expect("located cache entry");
                self.entries.push_back(entry);
            }
            return Ok(self
                .entries
                .back()
                .expect("nonempty block cache")
                .1
                .as_slice());
        }
        let decoded = load()?;
        if self.entries.len() >= BLOCK_CACHE_LIMIT {
            self.entries.pop_front();
        }
        self.entries.push_back((row_id, decoded));
        Ok(self
            .entries
            .back()
            .expect("nonempty block cache")
            .1
            .as_slice())
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn index_archive_into(
    tx: &rusqlite::Transaction<'_>,
    snapshot: &persistence_fjall::SourceReadSnapshot,
    registration: &super::Registration,
    slot: usize,
    slot_bases: &mut Vec<i64>,
    next_id: &mut i64,
    stable_epoch: Option<u64>,
    verified: &std::rc::Rc<std::cell::RefCell<super::super::verified_cache::VerifiedIndexCache>>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    use super::super::super::scan;
    use super::super::scratch::check_cancel;
    use rusqlite::params;

    let seal = &registration.seal;
    index_archive_locations(tx, snapshot, seal, slot, stable_epoch, verified, cancel)?;
    let base = *next_id;
    slot_bases.push(base);
    let mut insert_record = tx.prepare_cached("INSERT INTO records(id,bytes) VALUES(?1,?2)")?;
    let mut builder = BlockBuilder::default();
    let mut block_count = 0i64;
    let mut flush_block = |builder: &mut BlockBuilder| -> Result<()> {
        if builder.is_empty() {
            return Ok(());
        }
        let row_id = base
            .checked_add(block_count)
            .ok_or(Error::Limit("archive lookup record count"))?;
        let compressed = builder.finish()?;
        insert_record.execute(params![row_id, compressed.as_slice()])?;
        block_count = block_count
            .checked_add(1)
            .ok_or(Error::Limit("archive lookup record count"))?;
        Ok(())
    };
    scan::verify_record_bytes_with_ordinal(snapshot, seal, |_, bytes| {
        check_cancel(cancel)?;
        builder.push(bytes)?;
        if builder.len() >= RECORDS_PER_BLOCK {
            flush_block(&mut builder)?;
        }
        Ok(())
    })?;
    flush_block(&mut builder)?;
    *next_id = base
        .checked_add(block_count)
        .ok_or(Error::Limit("archive lookup record count"))?;
    Ok(())
}

fn index_archive_locations(
    tx: &rusqlite::Transaction<'_>,
    snapshot: &persistence_fjall::SourceReadSnapshot,
    seal: &persistence_sqlite::repositories::ArchiveSeal,
    slot: usize,
    stable_epoch: Option<u64>,
    verified: &std::rc::Rc<std::cell::RefCell<super::super::verified_cache::VerifiedIndexCache>>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    use super::super::super::{family, history, scan};
    use super::super::scratch::check_cancel;
    use super::{family_name_code, Index};
    use rusqlite::params;

    let mut insert =
        tx.prepare_cached("INSERT INTO locations(family,id,archive,ordinal) VALUES(?1,?2,?3,?4)")?;
    let mut insert_entry = |name: &str, key: &[u8], value: &[u8]| -> Result<()> {
        let id = history::history_id(name, &seal.storage_key, seal.count, key, value)?;
        let ordinal = u64::from_be_bytes(
            value
                .try_into()
                .map_err(|_| Error::Conflict("archive index ordinal"))?,
        );
        if let Some(code) = family_name_code(name) {
            insert.execute(params![code, id, slot, ordinal])?;
        }
        Ok(())
    };
    let ver_family = family(Index::Version);
    let head_family = family(Index::Head);
    let is_verified =
        stable_epoch.is_some_and(|e| verified.borrow().contains(e, &seal.storage_key));
    if is_verified {
        let mut ver_count = 0u64;
        for index in [Index::Version, Index::Reference, Index::BySubject] {
            let name = family(index);
            scan::visit_family(snapshot, name, &seal.storage_key, |key, value| {
                check_cancel(cancel)?;
                insert_entry(name, key, value)?;
                if index == Index::Version {
                    ver_count = ver_count
                        .checked_add(1)
                        .ok_or(Error::Limit("archive version count"))?;
                }
                Ok(())
            })?;
        }
        if ver_count != seal.count {
            return Err(Error::Conflict("archive lookup index"));
        }
        return Ok(());
    }
    let mut counts = [0u64; 2];
    let digest = scan::index_digest_visit(snapshot, &seal.storage_key, |name, key, value| {
        check_cancel(cancel)?;
        if name != "lineage.merkle.v1" {
            insert_entry(name, key, value)?;
            if name == head_family || name == ver_family {
                let idx = usize::from(name == ver_family);
                counts[idx] = counts[idx]
                    .checked_add(1)
                    .ok_or(Error::Limit("archive version count"))?;
            }
        }
        Ok(())
    })?;
    if digest != seal.index_digest || counts != [seal.count; 2] {
        return Err(Error::Conflict("archive lookup index"));
    }
    if let Some(epoch) = stable_epoch {
        verified.borrow_mut().record(epoch, &seal.storage_key);
    }
    Ok(())
}
