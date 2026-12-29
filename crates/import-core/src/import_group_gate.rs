use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

mod dispatch;
mod inputs;

pub use inputs::ImportInputs;
pub type ImportAdmission = Result<ImportGroupLease, ImportGroupGateError>;
pub const IMPORT_ADMISSION_TIMEOUT: Duration = Duration::from_secs(300);
const CANCEL_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportGroupGateError {
    Cancelled,
    TimedOut,
}

struct Request {
    group: String,
    ticket: u64,
    inputs: ImportInputs,
    deferred: Option<dispatch::Deferred>,
}

#[derive(Default)]
struct ActiveGroup {
    owners: HashMap<u64, ImportInputs>,
    publication: Arc<Mutex<()>>,
}

#[derive(Default)]
struct GateState {
    queue: VecDeque<Request>,
    groups: HashMap<String, ActiveGroup>,
    next_ticket: u64,
    dispatchers: usize,
}

impl GateState {
    fn push(
        &mut self,
        group: &str,
        inputs: ImportInputs,
        deferred: Option<dispatch::Deferred>,
    ) -> u64 {
        let ticket = self.next_ticket;
        self.next_ticket = self.next_ticket.wrapping_add(1);
        self.queue.push_back(Request {
            group: group.to_owned(),
            ticket,
            inputs,
            deferred,
        });
        ticket
    }

    fn eligible(&self, index: usize) -> bool {
        let candidate = &self.queue[index];
        if let Some(group) = self.groups.get(&candidate.group) {
            if group.owners.len() >= 2
                || group
                    .owners
                    .values()
                    .any(|active| active.conflicts(&candidate.inputs))
            {
                return false;
            }
        }
        // Only disjoint work can pass an earlier waiter. Exclusive requests form a barrier.
        !self.queue.iter().take(index).any(|earlier| {
            earlier.group == candidate.group && earlier.inputs.conflicts(&candidate.inputs)
        })
    }

    fn grant(&mut self, inner: &Arc<GateInner>, request: Request) -> ImportGroupLease {
        let group = self.groups.entry(request.group.clone()).or_default();
        group.owners.insert(request.ticket, request.inputs);
        ImportGroupLease {
            inner: Arc::clone(inner),
            group: request.group,
            ticket: request.ticket,
            publication: Arc::clone(&group.publication),
        }
    }
}

struct GateInner {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Clone)]
pub struct ImportGroupGate {
    inner: Arc<GateInner>,
}

impl ImportGroupGate {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(GateInner {
                state: Mutex::new(GateState::default()),
                changed: Condvar::new(),
            }),
        }
    }

    pub fn acquire(
        &self,
        group: &str,
        cancel_token: &AtomicBool,
        timeout: Duration,
    ) -> Result<ImportGroupLease, ImportGroupGateError> {
        let started = Instant::now();
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let ticket = state.push(group, ImportInputs::Exclusive, None);
        loop {
            if cancel_token.load(Ordering::Acquire) {
                state.queue.retain(|request| request.ticket != ticket);
                self.inner.changed.notify_all();
                return Err(ImportGroupGateError::Cancelled);
            }
            let index = state
                .queue
                .iter()
                .position(|request| request.ticket == ticket)
                .expect("synchronous ticket remains queued until its caller removes it");
            if state.eligible(index) {
                let request = state.queue.remove(index).expect("located ticket");
                return Ok(state.grant(&self.inner, request));
            }
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                state.queue.remove(index);
                self.inner.changed.notify_all();
                return Err(ImportGroupGateError::TimedOut);
            }
            let wait_slice = remaining.min(CANCEL_INTERVAL);
            state = self
                .inner
                .changed
                .wait_timeout(state, wait_slice)
                .unwrap_or_else(|error| error.into_inner())
                .0;
        }
    }
}

impl Default for ImportGroupGate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ImportGroupLease {
    inner: Arc<GateInner>,
    group: String,
    ticket: u64,
    publication: Arc<Mutex<()>>,
}

impl ImportGroupLease {
    pub fn publication(&self) -> std::sync::MutexGuard<'_, ()> {
        self.publication
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

impl Drop for ImportGroupLease {
    fn drop(&mut self) {
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(group) = state.groups.get_mut(&self.group) {
            group.owners.remove(&self.ticket);
            if group.owners.is_empty() {
                state.groups.remove(&self.group);
            }
            self.inner.changed.notify_all();
        }
    }
}

pub fn global_import_group_gate() -> &'static ImportGroupGate {
    static GATE: OnceLock<ImportGroupGate> = OnceLock::new();
    GATE.get_or_init(ImportGroupGate::new)
}

#[cfg(feature = "test-fixtures")]
pub fn acquire_import_group_slot(
    case_id: &str,
    cancel_token: &AtomicBool,
) -> Result<ImportGroupLease, ImportGroupGateError> {
    global_import_group_gate().acquire(case_id, cancel_token, IMPORT_ADMISSION_TIMEOUT)
}

#[cfg(test)]
#[path = "../tests/unit/import_group_gate.rs"]
mod tests;
