use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use evidence_access::structure_access::MftRecord;
use evidence_core::reader::ReaderResourceHold;

#[derive(Debug)]
pub struct MftBatch {
    pub start_record: u64,
    pub scanned_records: u64,
    pub logical_bytes: u64,
    pub records: Vec<MftRecord>,
    pub(super) lease: Option<MftBatchLease>,
}

struct WindowState {
    reserved: BTreeSet<u64>,
}

struct WindowCredits {
    capacity: usize,
    state: Mutex<WindowState>,
    changed: Condvar,
}

/// Credit and bytes follow the payload through read, delivery and transfer.
pub(super) struct MftBatchLease {
    credits: Arc<WindowCredits>,
    start_record: u64,
    pub(super) resources: Option<Arc<dyn ReaderResourceHold>>,
}

impl std::fmt::Debug for MftBatchLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MftBatchLease")
            .field("start_record", &self.start_record)
            .finish_non_exhaustive()
    }
}

impl Drop for MftBatchLease {
    fn drop(&mut self) {
        self.resources = None;
        self.credits
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reserved
            .remove(&self.start_record);
        self.credits.changed.notify_all();
    }
}

pub(super) struct MftWindow {
    credits: Arc<WindowCredits>,
}

impl MftWindow {
    pub fn new(capacity: usize) -> Self {
        Self {
            credits: Arc::new(WindowCredits {
                capacity: capacity.max(1),
                state: Mutex::new(WindowState {
                    reserved: BTreeSet::new(),
                }),
                changed: Condvar::new(),
            }),
        }
    }

    pub(super) fn capacity(&self) -> usize {
        self.credits.capacity
    }

    pub(super) fn reserve(&self, start_record: u64) -> Option<MftBatchLease> {
        let mut state = self.credits.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.reserved.len() >= self.credits.capacity {
            return None;
        }
        state.reserved.insert(start_record).then(|| MftBatchLease {
            credits: Arc::clone(&self.credits),
            start_record,
            resources: None,
        })
    }

    pub(super) fn wait(&self, timeout: Duration) {
        let state = self.credits.state.lock().unwrap_or_else(|e| e.into_inner());
        drop(
            self.credits
                .changed
                .wait_timeout(state, timeout)
                .unwrap_or_else(|e| e.into_inner()),
        );
    }

    pub(super) fn outstanding(&self) -> usize {
        self.credits
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reserved
            .len()
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/parallel_enum/batch_pipeline.rs"]
mod tests;
