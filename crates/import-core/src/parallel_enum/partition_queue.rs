//! Partition dispatch preserves serial source domains without folding unrelated
//! reader capabilities into one process-wide minimum.
use super::{ParallelEnumError, PartitionWork};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Condvar, Mutex,
};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ReaderDomain {
    Unknown,
    Factory(usize),
}

struct State {
    pending: VecDeque<PartitionWork>,
    serial_active: BTreeSet<ReaderDomain>,
}

pub(super) struct PartitionQueue {
    state: Mutex<State>,
    changed: Condvar,
    stopped: AtomicBool,
}

pub(super) struct PartitionLease<'a> {
    queue: &'a PartitionQueue,
    serial: Option<ReaderDomain>,
}

fn serial_domain(work: &PartitionWork) -> Option<ReaderDomain> {
    let Some(factory) = &work.reader_factory else {
        return Some(ReaderDomain::Unknown);
    };
    let capabilities = factory.capabilities();
    if !capabilities.independent_cursor || !capabilities.stable_snapshot {
        return Some(ReaderDomain::Unknown);
    }
    // Shared factory identity bounds finite reader capability across partitions.
    // Paths are not physical-device identities. Verified unlimited factories
    // retain their existing lower-level physical I/O domain governor.
    (capabilities.max_concurrent_readers != usize::MAX).then_some(ReaderDomain::Factory(
        std::sync::Arc::as_ptr(factory) as *const () as usize,
    ))
}

impl PartitionQueue {
    pub(super) fn new(partitions: Vec<PartitionWork>) -> Self {
        Self {
            state: Mutex::new(State {
                pending: partitions.into(),
                serial_active: BTreeSet::new(),
            }),
            changed: Condvar::new(),
            stopped: AtomicBool::new(false),
        }
    }

    pub(super) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.changed.notify_all();
    }

    pub(super) fn take(
        &self,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> Result<Option<(PartitionWork, PartitionLease<'_>)>, ParallelEnumError> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        loop {
            ParallelEnumError::check_active(cancel, deadline)?;
            if self.stopped.load(Ordering::Acquire) || state.pending.is_empty() {
                return Ok(None);
            }
            let next = state.pending.iter().position(|work| {
                serial_domain(work).is_none_or(|domain| !state.serial_active.contains(&domain))
            });
            if let Some(index) = next {
                let work = state.pending.remove(index).expect("queued partition");
                let serial = serial_domain(&work);
                if let Some(domain) = &serial {
                    state.serial_active.insert(*domain);
                }
                return Ok(Some((
                    work,
                    PartitionLease {
                        queue: self,
                        serial,
                    },
                )));
            }
            state = self
                .changed
                .wait_timeout(state, Duration::from_millis(10))
                .unwrap_or_else(|error| error.into_inner())
                .0;
        }
    }
}

impl Drop for PartitionLease<'_> {
    fn drop(&mut self) {
        if let Some(domain) = &self.serial {
            self.queue
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .serial_active
                .remove(domain);
            self.queue.changed.notify_all();
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/parallel_enum/partition_queue.rs"]
mod tests;
