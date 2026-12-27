use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;

use source_kernel::task_runtime::{ReservedTask, TaskResult};

use super::{
    GateState, ImportAdmission, ImportGroupGate, ImportGroupGateError, ImportInputs,
    CANCEL_INTERVAL, IMPORT_ADMISSION_TIMEOUT,
};

pub(super) struct Deferred {
    cancel: Arc<AtomicBool>,
    queued: Instant,
    registration: ReservedTask,
    body: Box<dyn FnOnce(ImportAdmission) -> TaskResult + Send>,
}

impl Deferred {
    fn rejection(&self) -> Option<ImportGroupGateError> {
        if self.cancel.load(Ordering::Acquire) {
            Some(ImportGroupGateError::Cancelled)
        } else if self.queued.elapsed() >= IMPORT_ADMISSION_TIMEOUT {
            Some(ImportGroupGateError::TimedOut)
        } else {
            None
        }
    }
}

impl ImportGroupGate {
    /// The process gate owns two execution lanes. A separate settlement lane keeps
    /// queued cancellation and timeout delivery independent of long-running reads.
    pub fn enqueue(
        &'static self,
        case_id: &str,
        inputs: ImportInputs,
        cancel: Arc<AtomicBool>,
        registration: ReservedTask,
        body: impl FnOnce(ImportAdmission) -> TaskResult + Send + 'static,
    ) -> std::io::Result<()> {
        let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        while state.dispatchers < 3 {
            let index = state.dispatchers;
            std::thread::Builder::new()
                .name(format!("import-dispatch-{index}"))
                .spawn(move || self.dispatch(index == 0))?;
            state.dispatchers += 1;
        }
        let work = Deferred {
            cancel,
            queued: Instant::now(),
            registration,
            body: Box::new(body),
        };
        state.push(case_id, inputs, Some(work));
        self.inner.changed.notify_all();
        Ok(())
    }

    fn dispatch(&self, settlement: bool) {
        loop {
            let (task, admission) = self.next_ready(settlement);
            task.registration.run(move || (task.body)(admission));
        }
    }

    fn next_ready(&self, settlement: bool) -> (Deferred, ImportAdmission) {
        let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some((index, rejection)) = candidate(&state, settlement) {
                let mut request = state.queue.remove(index).expect("selected queued import");
                let task = request.deferred.take().expect("selected deferred import");
                let admission = match rejection {
                    Some(error) => Err(error),
                    None => Ok(state.grant(&self.inner, request)),
                };
                self.inner.changed.notify_all();
                return (task, admission);
            }
            state = if settlement && state.queue.iter().any(|item| item.deferred.is_some()) {
                self.inner
                    .changed
                    .wait_timeout(state, CANCEL_INTERVAL)
                    .unwrap_or_else(|e| e.into_inner())
                    .0
            } else {
                self.inner
                    .changed
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner())
            };
        }
    }
}

fn candidate(state: &GateState, settlement: bool) -> Option<(usize, Option<ImportGroupGateError>)> {
    state.queue.iter().enumerate().find_map(|(index, request)| {
        let task = request.deferred.as_ref()?;
        let rejection = task.rejection();
        match (settlement, rejection) {
            (true, Some(_)) => Some((index, rejection)),
            (false, None) if state.eligible(index) => Some((index, None)),
            _ => None,
        }
    })
}
