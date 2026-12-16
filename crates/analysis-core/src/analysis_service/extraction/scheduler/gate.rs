use crate::analysis_service::{cancellation::ensure_not_cancelled, error::AnalysisServiceError};
use std::{
    collections::HashMap,
    sync::{atomic::AtomicBool, Arc, Mutex, MutexGuard, OnceLock, TryLockError, Weak},
    time::{Duration, Instant},
};

type Gates = Mutex<HashMap<(String, String), Weak<ExtractionGate>>>;

pub(crate) fn source_extraction_gate(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    case_id: &str,
) -> Result<Arc<ExtractionGate>, AnalysisServiceError> {
    static GATES: OnceLock<Gates> = OnceLock::new();
    let source =
        persistence_source::repositories::source_meta_repo::SourceMetaRepo::new(connection)
            .read("data_source_id")?
            .ok_or_else(|| {
                AnalysisServiceError::InvalidInput("source identity is missing".into())
            })?;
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

pub(crate) struct ExtractionGate(Mutex<()>);

impl ExtractionGate {
    pub(in crate::analysis_service::extraction) fn new() -> Self {
        Self(Mutex::new(()))
    }

    pub(crate) fn acquire(
        &self,
        cancel: &AtomicBool,
        mut waiting: impl FnMut(Duration),
    ) -> Result<MutexGuard<'_, ()>, AnalysisServiceError> {
        let started = Instant::now();
        let mut last_report = None::<Instant>;
        loop {
            ensure_not_cancelled(cancel)?;
            match self.0.try_lock() {
                Ok(guard) => return Ok(guard),
                Err(TryLockError::Poisoned(_)) => panic!("analysis source gate lock poisoned"),
                Err(TryLockError::WouldBlock) => {
                    if last_report.is_none_or(|last| last.elapsed() >= Duration::from_secs(1)) {
                        waiting(started.elapsed());
                        last_report = Some(Instant::now());
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    }
}
