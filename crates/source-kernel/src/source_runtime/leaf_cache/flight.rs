use std::{
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::{store::UnitKey, Inner, LeafCacheError, LeafReadKey, VerifiedLeafBuffer};

enum State {
    Loading,
    Complete(Result<Arc<VerifiedLeafBuffer>, LeafCacheError>),
}

pub(super) struct Flight {
    pub(super) key: LeafReadKey,
    state: Mutex<State>,
    changed: Condvar,
    invalidated: AtomicBool,
    loading: AtomicBool,
    waiting: AtomicUsize,
    consumers: AtomicUsize,
    pub(super) shared_cancel: AtomicBool,
}

impl Flight {
    pub(super) fn new(key: LeafReadKey) -> Self {
        Self {
            key,
            state: Mutex::new(State::Loading),
            changed: Condvar::new(),
            invalidated: AtomicBool::new(false),
            loading: AtomicBool::new(true),
            waiting: AtomicUsize::new(0),
            consumers: AtomicUsize::new(0),
            shared_cancel: AtomicBool::new(false),
        }
    }

    pub(super) fn is_loading(&self) -> bool {
        self.loading.load(Ordering::Acquire)
    }

    pub(super) fn retained_bytes(&self) -> (u64, bool) {
        let state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        match &*state {
            State::Complete(Ok(buffer)) => (
                buffer.bytes.capacity() as u64,
                Arc::strong_count(buffer) == 1,
            ),
            _ => (0, false),
        }
    }

    pub(super) fn waiting(&self) -> usize {
        self.waiting.load(Ordering::Acquire)
    }

    pub(super) fn subscribe(self: &Arc<Self>) -> Result<Subscription, LeafCacheError> {
        let _state = self.state.lock().map_err(|_| LeafCacheError::Poisoned)?;
        self.require_valid()?;
        if self.shared_cancel.load(Ordering::Acquire) {
            return Err(LeafCacheError::AllConsumersCancelled);
        }
        self.consumers.fetch_add(1, Ordering::AcqRel);
        Ok(Subscription(self.clone()))
    }

    pub(super) fn cancel_if_no_consumers(&self) -> Result<(), LeafCacheError> {
        let _state = self.state.lock().map_err(|_| LeafCacheError::Poisoned)?;
        self.require_valid()?;
        if self.consumers.load(Ordering::Acquire) == 0 {
            self.shared_cancel.store(true, Ordering::Release);
            Err(LeafCacheError::AllConsumersCancelled)
        } else {
            Ok(())
        }
    }

    pub(super) fn require_valid(&self) -> Result<(), LeafCacheError> {
        if self.invalidated.load(Ordering::Acquire) {
            Err(LeafCacheError::Invalidated)
        } else {
            Ok(())
        }
    }

    pub(super) fn invalidate(&self) {
        self.shared_cancel.store(true, Ordering::Release);
        self.invalidated.store(true, Ordering::Release);
        self.changed.notify_all();
    }

    pub(super) fn wait(
        &self,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> Result<Arc<VerifiedLeafBuffer>, LeafCacheError> {
        let _waiting = Waiting::new(&self.waiting);
        let mut state = self.state.lock().map_err(|_| LeafCacheError::Poisoned)?;
        loop {
            check_active(cancel, deadline)?;
            self.require_valid()?;
            match &*state {
                State::Complete(result) => return result.clone(),
                State::Loading => {
                    state = self
                        .changed
                        .wait_timeout(state, Duration::from_millis(10))
                        .map_err(|_| LeafCacheError::Poisoned)?
                        .0;
                }
            }
        }
    }

    fn complete(
        &self,
        result: Result<Arc<VerifiedLeafBuffer>, LeafCacheError>,
    ) -> Result<Arc<VerifiedLeafBuffer>, LeafCacheError> {
        let mut state = self.state.lock().map_err(|_| LeafCacheError::Poisoned)?;
        let result = self.require_valid().and(result);
        *state = State::Complete(result.clone());
        self.loading.store(false, Ordering::Release);
        self.changed.notify_all();
        result
    }
}

pub(super) struct Subscription(Arc<Flight>);

impl Drop for Subscription {
    fn drop(&mut self) {
        self.0.consumers.fetch_sub(1, Ordering::AcqRel);
    }
}

struct Waiting<'a>(&'a AtomicUsize);

impl<'a> Waiting<'a> {
    fn new(counter: &'a AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::AcqRel);
        Self(counter)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(super) struct FlightOwner {
    inner: Arc<Inner>,
    unit: UnitKey,
    flight: Arc<Flight>,
    finished: bool,
}

impl FlightOwner {
    pub(super) fn new(inner: Arc<Inner>, unit: UnitKey, flight: Arc<Flight>) -> Self {
        Self {
            inner,
            unit,
            flight,
            finished: false,
        }
    }

    pub(super) fn finish(
        &mut self,
        result: Result<Arc<VerifiedLeafBuffer>, LeafCacheError>,
    ) -> Result<Arc<VerifiedLeafBuffer>, LeafCacheError> {
        let result = self.flight.complete(result);
        if result.is_err() {
            self.inner.remove(&self.unit, &self.flight)?;
        }
        self.finished = true;
        result
    }
}

impl Drop for FlightOwner {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.flight.complete(Err(LeafCacheError::LoadAborted));
            let _ = self.inner.remove(&self.unit, &self.flight);
        }
    }
}

pub(super) fn check_active(
    cancel: &AtomicBool,
    deadline: Option<u64>,
) -> Result<(), LeafCacheError> {
    if cancel.load(Ordering::Acquire) {
        return Err(LeafCacheError::Cancelled);
    }
    if let Some(deadline) = deadline {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(std::io::Error::other)?;
        if elapsed.as_millis() >= u128::from(deadline) {
            return Err(LeafCacheError::DeadlineExceeded);
        }
    }
    Ok(())
}
