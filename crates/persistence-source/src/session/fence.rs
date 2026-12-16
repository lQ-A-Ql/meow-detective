use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use persistence_sqlite::{DbError, DbResult};

#[derive(Clone, Default)]
pub(super) struct FenceState {
    inner: Arc<FenceInner>,
}

#[derive(Default)]
struct FenceInner {
    entries: Mutex<Vec<FenceEntry>>,
    next_token: AtomicU64,
    rejected: AtomicBool,
}

struct FenceEntry {
    token: u64,
    abort: Box<dyn FnMut() -> bool + Send + 'static>,
    rejected: Arc<AtomicBool>,
}

pub(super) struct FenceToken {
    owner: Arc<FenceInner>,
    token: u64,
    rejected: Arc<AtomicBool>,
}

impl FenceToken {
    pub(super) fn rejected(&self) -> bool {
        self.rejected.load(Ordering::Acquire)
    }
}

impl FenceState {
    pub(super) fn push(
        &self,
        abort: impl FnMut() -> bool + Send + 'static,
    ) -> DbResult<FenceToken> {
        let mut entries = self.lock_entries()?;
        let token = loop {
            let token = self.inner.next_token.fetch_add(1, Ordering::Relaxed);
            if !entries.iter().any(|entry| entry.token == token) {
                break token;
            }
        };
        let rejected = Arc::new(AtomicBool::new(self.inner.rejected.load(Ordering::Acquire)));
        entries.push(FenceEntry {
            token,
            abort: Box::new(abort),
            rejected: Arc::clone(&rejected),
        });
        Ok(FenceToken {
            owner: Arc::clone(&self.inner),
            token,
            rejected,
        })
    }

    /// Removes only the top fence. A mismatch rejects all active scopes and fails closed.
    pub(super) fn pop(&self, token: FenceToken) -> DbResult<bool> {
        let mut entries = self.lock_entries()?;
        if !Arc::ptr_eq(&self.inner, &token.owner)
            || entries
                .last()
                .is_none_or(|entry| entry.token != token.token)
        {
            token.rejected.store(true, Ordering::Release);
            token.owner.rejected.store(true, Ordering::Release);
            self.reject_all(&entries);
            return Err(Self::invalid_stack());
        }
        let entry = entries.pop();
        drop(entries);
        drop(entry);
        Ok(token.rejected())
    }

    /// Commit-hook entry point. Predicate panic and poisoned locks always abort the commit.
    pub(super) fn evaluate(&self) -> bool {
        let mut entries = match self.inner.entries.lock() {
            Ok(entries) => entries,
            Err(poisoned) => {
                let entries = poisoned.into_inner();
                self.reject_all(&entries);
                return true;
            }
        };
        if self.inner.rejected.load(Ordering::Acquire)
            || entries
                .iter()
                .any(|entry| entry.rejected.load(Ordering::Acquire))
        {
            self.reject_all(&entries);
            return true;
        }

        let mut abort = false;
        for entry in entries.iter_mut() {
            abort |= catch_unwind(AssertUnwindSafe(&mut entry.abort)).unwrap_or(true);
        }
        if abort {
            self.reject_all(&entries);
        }
        abort
    }

    fn lock_entries(&self) -> DbResult<MutexGuard<'_, Vec<FenceEntry>>> {
        self.inner.entries.lock().map_err(|poisoned| {
            self.reject_all(poisoned.get_ref());
            DbError::System("source commit fence state is poisoned".to_string())
        })
    }

    fn reject_all(&self, entries: &[FenceEntry]) {
        self.inner.rejected.store(true, Ordering::Release);
        for entry in entries {
            entry.rejected.store(true, Ordering::Release);
        }
    }

    fn invalid_stack() -> DbError {
        DbError::System("source commit fence stack is not properly nested".to_string())
    }
}
