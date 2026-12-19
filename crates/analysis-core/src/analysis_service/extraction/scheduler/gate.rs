use crate::analysis_service::{cancellation::ensure_not_cancelled, error::AnalysisServiceError};
use std::{
    collections::HashMap,
    sync::{atomic::AtomicBool, Arc, Condvar, Mutex, OnceLock, Weak},
    time::{Duration, Instant},
};

type Gates = Mutex<HashMap<(String, String), Weak<ExtractionGate>>>;

pub(crate) fn source_extraction_gate(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    case_id: &str,
) -> Result<Arc<ExtractionGate>, AnalysisServiceError> {
    static GATES: OnceLock<Gates> = OnceLock::new();
    let source = persistence_source::repositories::SourceMetaRepo::new(connection)
        .read("data_source_id")?
        .ok_or_else(|| AnalysisServiceError::InvalidInput("source identity is missing".into()))?;
    let mut gates = GATES
        .get_or_init(Mutex::default)
        .lock()
        .expect("analysis source gates lock poisoned");
    gates.retain(|_, gate| gate.strong_count() > 0);
    let key = (case_id.to_owned(), source);
    if let Some(gate) = gates.get(&key).and_then(Weak::upgrade) {
        return Ok(gate);
    }
    let gate = Arc::new(ExtractionGate::new());
    gates.insert(key, Arc::downgrade(&gate));
    Ok(gate)
}

pub(crate) struct ExtractionGate {
    occupied: Mutex<bool>,
    changed: Condvar,
}

pub(crate) struct ExtractionGuard<'a>(&'a ExtractionGate);

impl Drop for ExtractionGuard<'_> {
    fn drop(&mut self) {
        {
            let mut occupied = self.0.occupied.lock().unwrap_or_else(|p| p.into_inner());
            *occupied = false;
        }
        self.0.changed.notify_one();
    }
}

impl ExtractionGate {
    pub(in crate::analysis_service::extraction) fn new() -> Self {
        Self {
            occupied: Mutex::new(false),
            changed: Condvar::new(),
        }
    }

    pub(crate) fn acquire(
        &self,
        cancel: &AtomicBool,
        mut waiting: impl FnMut(Duration),
    ) -> Result<ExtractionGuard<'_>, AnalysisServiceError> {
        let started = Instant::now();
        let mut last_report = None::<Instant>;
        let mut occupied = self.occupied.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            ensure_not_cancelled(cancel)?;
            if !*occupied {
                *occupied = true;
                return Ok(ExtractionGuard(self));
            }
            if last_report.is_none_or(|last| last.elapsed() >= Duration::from_secs(1)) {
                // Callbacks may re-enter other gates or drop the current owner.
                // Re-lock and recheck the predicate before waiting.
                drop(occupied);
                waiting(started.elapsed());
                last_report = Some(Instant::now());
                occupied = self.occupied.lock().unwrap_or_else(|p| p.into_inner());
                continue;
            }
            // Raw AtomicBool has no notification hook. Retain the established
            // cancellation recheck interval, not a wall-clock scheduling claim.
            occupied = self
                .changed
                .wait_timeout(occupied, Duration::from_millis(25))
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }
}
