use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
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
    trace_id: Option<u64>,
}

impl DatabaseCloseGuard {
    pub(crate) fn opened(workers: usize, sealed_at_open: bool, catalog_backed: bool) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let mut guard = Self::default();
        if tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE) {
            let db_instance = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            guard.trace_id = Some(db_instance);
            tracing::trace!(target: "meow_import_postprocess", stage = "fjallDatabaseOpened",
                db_instance, workers, sealed_at_open, catalog_backed, "Fjall database opened");
        }
        guard
    }

    pub(crate) fn signal(&self) -> Arc<DatabaseCloseSignal> {
        Arc::clone(&self.signal)
    }
}

impl Drop for DatabaseCloseGuard {
    fn drop(&mut self) {
        let guard = self
            .signal
            .wait
            .lock()
            .expect("database close signal lock poisoned");
        self.signal.completed.store(true, Ordering::Release);
        self.signal.changed.notify_all();
        drop(guard);
        if let Some(db_instance) = self.trace_id {
            tracing::trace!(target: "meow_import_postprocess", stage = "fjallDatabaseClosed",
                db_instance, "Fjall database closed");
        }
    }
}
