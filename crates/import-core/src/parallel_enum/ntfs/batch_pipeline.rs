use std::collections::{BTreeMap, BTreeSet};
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
    next_record: u64,
}

struct WindowCredits {
    capacity: usize,
    state: Mutex<WindowState>,
    changed: Condvar,
}

/// Credit and bytes follow the payload through running, channel, reorder and consume.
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

/// Ordered window whose credits cover all outstanding work, not just ready batches.
pub struct OrderedMftWindow {
    credits: Arc<WindowCredits>,
    ready: Mutex<BTreeMap<u64, MftBatch>>,
}

impl OrderedMftWindow {
    pub fn new(capacity: usize) -> Self {
        Self {
            credits: Arc::new(WindowCredits {
                capacity: capacity.max(1),
                state: Mutex::new(WindowState {
                    reserved: BTreeSet::new(),
                    next_record: 0,
                }),
                changed: Condvar::new(),
            }),
            ready: Mutex::new(BTreeMap::new()),
        }
    }

    pub(super) fn capacity(&self) -> usize {
        self.credits.capacity
    }

    pub(super) fn reserve(&self, start_record: u64) -> Option<MftBatchLease> {
        let mut state = self.credits.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.reserved.len() >= self.credits.capacity || start_record < state.next_record {
            return None;
        }
        state.reserved.insert(start_record).then(|| MftBatchLease {
            credits: Arc::clone(&self.credits),
            start_record,
            resources: None,
        })
    }

    pub fn submit(&self, batch: MftBatch) -> Result<(), MftBatch> {
        let state = self.credits.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut ready = self.ready.lock().unwrap_or_else(|e| e.into_inner());
        if batch.scanned_records == 0
            || !state.reserved.contains(&batch.start_record)
            || !batch.lease.as_ref().is_some_and(|lease| {
                lease.start_record == batch.start_record
                    && Arc::ptr_eq(&lease.credits, &self.credits)
            })
            || ready.contains_key(&batch.start_record)
        {
            return Err(batch);
        }
        ready.insert(batch.start_record, batch);
        Ok(())
    }

    pub fn take_next(&self) -> Option<MftBatch> {
        let mut state = self.credits.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut ready = self.ready.lock().unwrap_or_else(|e| e.into_inner());
        let batch = ready.remove(&state.next_record)?;
        state.next_record = state.next_record.saturating_add(batch.scanned_records);
        Some(batch)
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
