use std::collections::{HashMap, VecDeque};

use persistence_fjall::{KeyspaceName, ScanDirection, SourceReadSnapshot};
use persistence_sqlite::repositories::ArchiveSeal;

use super::super::super::{record_key, storage_error, Error, Result};

const WINDOW_ROWS: usize = 256;
const WINDOW_BYTES: usize = 8 * 1024 * 1024;
const READ_AHEAD: usize = 32;

/// A bounded window of records from the verified Meta epoch, shared by all slots.
#[derive(Default)]
pub(super) struct RecordWindow {
    records: HashMap<(usize, u64), Vec<u8>>,
    order: VecDeque<(usize, u64)>,
    bytes: usize,
}

impl RecordWindow {
    pub(super) fn warm(&mut self, slot: usize, ordinal: u64, total: u64, bytes: &[u8]) {
        if total <= WINDOW_ROWS as u64 {
            self.remember((slot, ordinal), bytes.to_vec());
        }
    }

    fn remember(&mut self, key: (usize, u64), bytes: Vec<u8>) {
        if self.records.contains_key(&key) {
            return;
        }
        while self.order.len() >= WINDOW_ROWS || self.bytes + bytes.len() > WINDOW_BYTES {
            let old = self.order.pop_front().expect("nonempty record window");
            self.bytes -= self
                .records
                .remove(&old)
                .expect("record window entry")
                .len();
        }
        self.bytes += bytes.len();
        self.order.push_back(key);
        self.records.insert(key, bytes);
    }

    pub(super) fn get(&self, slot: usize, ordinal: u64) -> Option<&[u8]> {
        self.records.get(&(slot, ordinal)).map(Vec::as_slice)
    }

    pub(super) fn load(
        &mut self,
        snapshot: &SourceReadSnapshot,
        seal: &ArchiveSeal,
        slot: usize,
        ordinal: u64,
    ) -> Result<()> {
        if ordinal == 0 || ordinal > seal.count {
            return Err(Error::Conflict("archive lookup ordinal"));
        }
        let cursor = record_key(&seal.storage_key, ordinal - 1)?;
        let prefix = &cursor[..cursor.len() - size_of::<u64>()];
        let limit = (seal.count - ordinal + 1).min(READ_AHEAD as u64) as usize;
        let page = snapshot
            .keyset_bounded(
                KeyspaceName::Meta,
                prefix,
                Some(&cursor),
                ScanDirection::Forward,
                limit,
                WINDOW_BYTES,
            )
            .map_err(storage_error)?;
        // Insert the requested record last so overlapping windows cannot evict it.
        for (offset, entry) in page.entries.into_iter().enumerate().rev() {
            let position = ordinal + offset as u64;
            if entry.key != record_key(&seal.storage_key, position)? {
                return Err(Error::Conflict("archive record order"));
            }
            self.remember((slot, position), entry.value);
        }
        Ok(())
    }
}
