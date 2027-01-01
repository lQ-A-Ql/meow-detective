use std::collections::{HashMap, VecDeque};

const WINDOW_ROWS: usize = 256;
const WINDOW_BYTES: usize = 8 * 1024 * 1024;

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
}
