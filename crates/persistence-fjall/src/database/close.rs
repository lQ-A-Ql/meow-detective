use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};

use crate::{FjallStorageError, Result};

#[derive(Default)]
pub(crate) struct DatabaseCloseSignal {
    completed: AtomicBool,
    wait: Mutex<()>,
    changed: Condvar,
}

impl DatabaseCloseSignal {
    pub(crate) fn is_completed(&self) -> bool {
        self.completed.load(Ordering::Acquire)
    }

    pub(crate) fn wait(&self) -> Result<()> {
        let mut guard = self
            .wait
            .lock()
            .map_err(|_| FjallStorageError::LockPoisoned)?;
        while !self.is_completed() {
            guard = self
                .changed
                .wait(guard)
                .map_err(|_| FjallStorageError::LockPoisoned)?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct DatabaseCloseGuard {
    signal: Arc<DatabaseCloseSignal>,
}

impl DatabaseCloseGuard {
    pub(crate) fn signal(&self) -> Arc<DatabaseCloseSignal> {
        Arc::clone(&self.signal)
    }
}

impl Drop for DatabaseCloseGuard {
    fn drop(&mut self) {
        let _guard = self
            .signal
            .wait
            .lock()
            .expect("database close signal lock poisoned");
        self.signal.completed.store(true, Ordering::Release);
        self.signal.changed.notify_all();
    }
}
