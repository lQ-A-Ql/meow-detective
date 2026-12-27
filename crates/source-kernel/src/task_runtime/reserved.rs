use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{atomic::AtomicBool, Arc};

use super::{registry::TaskRegistry, TaskManager, TaskRegistrationError, TaskResult, TaskScope};

/// A scoped task waiting in an external scheduler. It participates in cancellation,
/// duplicate detection and retirement before the scheduler assigns a worker.
#[must_use]
pub struct ReservedTask {
    registry: Arc<TaskRegistry>,
    id: Option<String>,
}

impl TaskManager {
    pub fn reserve_scoped(
        &self,
        id: String,
        scope: &TaskScope,
        cancel: &Arc<AtomicBool>,
    ) -> Result<ReservedTask, TaskRegistrationError> {
        self.registry.register(&id, Some(scope), cancel)?;
        Ok(ReservedTask {
            registry: self.registry.clone(),
            id: Some(id),
        })
    }
}

impl ReservedTask {
    pub fn run(mut self, body: impl FnOnce() -> TaskResult) {
        let result = catch_unwind(AssertUnwindSafe(body))
            .unwrap_or_else(|_| Err("Task panicked".to_string()));
        if let Some(id) = self.id.take() {
            self.registry.complete(id, result);
        }
    }
}

impl Drop for ReservedTask {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            self.registry
                .complete(id, Err("Task was not dispatched".into()));
        }
    }
}
