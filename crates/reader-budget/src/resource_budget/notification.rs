use std::{
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

/// Versioned resource notification shared by every scope in a pool tree.
/// Capture the version before testing a predicate to avoid lost wakeups.
#[derive(Clone, Default)]
pub struct ResourceChange(Arc<Change>);

#[derive(Default)]
struct Change {
    version: Mutex<u64>,
    changed: Condvar,
}

impl ResourceChange {
    pub fn version(&self) -> u64 {
        *self.0.version.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Also used after setting a cancellation flag; a bare AtomicBool cannot wake a waiter.
    pub fn notify(&self) {
        let mut version = self.0.version.lock().unwrap_or_else(|p| p.into_inner());
        *version = version.wrapping_add(1);
        drop(version);
        self.0.changed.notify_all();
    }

    pub fn wait_for_change(&self, observed: u64, timeout: Duration) -> u64 {
        let version = self.0.version.lock().unwrap_or_else(|p| p.into_inner());
        let (version, _) = self
            .0
            .changed
            .wait_timeout_while(version, timeout, |current| *current == observed)
            .unwrap_or_else(|p| p.into_inner());
        *version
    }
}
