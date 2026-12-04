use std::{
    error::Error,
    io,
    sync::{atomic::AtomicBool, Arc, Condvar, Mutex},
    time::Duration,
};

use super::{check_active, lock_error, ValidatedReceipt};

enum ReceiptState {
    Pending,
    Reading,
    Ready(Arc<ValidatedReceipt>),
    Failed,
}

pub(super) enum ScopeFailure {
    ContentConflict,
    Revoked,
}

pub(super) struct ReceiptEntry {
    state: Mutex<ReceiptState>,
    changed: Condvar,
}

pub(super) enum ReceiptAccess {
    Ready(Arc<ValidatedReceipt>),
    Build(ReceiptBuild),
}

pub(super) struct ReceiptBuild {
    entry: Arc<ReceiptEntry>,
    previous: Option<Arc<ValidatedReceipt>>,
    finished: bool,
}

impl ReceiptEntry {
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(ReceiptState::Pending),
            changed: Condvar::new(),
        }
    }

    pub(super) fn is_unused(&self) -> io::Result<bool> {
        Ok(match &*self.state.lock().map_err(lock_error)? {
            ReceiptState::Ready(receipt) => Arc::strong_count(receipt) == 1,
            ReceiptState::Reading => false,
            ReceiptState::Pending | ReceiptState::Failed => true,
        })
    }

    pub(super) fn acquire(
        self: &Arc<Self>,
        cancel: &AtomicBool,
        deadline: Option<u64>,
        fresh: bool,
    ) -> io::Result<ReceiptAccess> {
        let mut state = self.state.lock().map_err(lock_error)?;
        loop {
            check_active(cancel, deadline)?;
            match &*state {
                ReceiptState::Failed => {
                    return Err(io::Error::other("verification failed in this owner window"));
                }
                ReceiptState::Ready(receipt) if !fresh => {
                    receipt.validate()?;
                    return Ok(ReceiptAccess::Ready(receipt.clone()));
                }
                ReceiptState::Reading => {
                    state = self
                        .changed
                        .wait_timeout(state, Duration::from_millis(10))
                        .map_err(lock_error)?
                        .0;
                }
                _ => {
                    let previous = match std::mem::replace(&mut *state, ReceiptState::Reading) {
                        ReceiptState::Ready(receipt) => Some(receipt),
                        _ => None,
                    };
                    return Ok(ReceiptAccess::Build(ReceiptBuild {
                        entry: self.clone(),
                        previous,
                        finished: false,
                    }));
                }
            }
        }
    }
}

impl ReceiptBuild {
    pub(super) fn finish(mut self, result: &io::Result<Arc<ValidatedReceipt>>) -> io::Result<()> {
        let mut state = self.entry.state.lock().map_err(lock_error)?;
        *state = match result {
            Ok(receipt) => ReceiptState::Ready(receipt.clone()),
            Err(error) if scope_failure(error).is_none() => match self.previous.take() {
                Some(receipt) => ReceiptState::Ready(receipt),
                None => ReceiptState::Pending,
            },
            Err(_) => ReceiptState::Failed,
        };
        self.finished = true;
        self.entry.changed.notify_all();
        Ok(())
    }
}

impl Drop for ReceiptBuild {
    fn drop(&mut self) {
        if !self.finished {
            let mut state = self
                .entry
                .state
                .lock()
                .expect("receipt build state poisoned");
            *state = self
                .previous
                .take()
                .map_or(ReceiptState::Failed, ReceiptState::Ready);
            self.entry.changed.notify_all();
        }
    }
}

pub(super) fn scope_failure(error: &io::Error) -> Option<ScopeFailure> {
    let mut current: Option<&(dyn Error + 'static)> = Some(error);
    while let Some(error) = current {
        if error.downcast_ref::<io::Error>().is_some_and(|error| {
            matches!(
                error.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
            )
        }) {
            return Some(ScopeFailure::ContentConflict);
        }
        if error.is::<crate::source_runtime::lease::SourceInvalidated>() {
            return Some(ScopeFailure::Revoked);
        }
        current = if let Some(error) = error.downcast_ref::<io::Error>() {
            error.get_ref().map(|error| error as &(dyn Error + 'static))
        } else {
            error.source()
        };
    }
    None
}
