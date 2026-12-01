use std::{any::Any, sync::atomic::Ordering};

use super::{ActivityCompletion, ActivityWorkerPool, RuntimeError, MAX_COMPLETION_WAIT};

type PanicPayload = Box<dyn Any + Send + 'static>;

impl<P: Send> ActivityWorkerPool<'_, P> {
    /// Stop accepting work and cancel accepted work through the run's actual
    /// cancellation flag. Queued items still produce cancellation completions.
    pub fn stop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        if !self.outstanding.is_empty() {
            self.context.cancel.store(true, Ordering::Release);
        }
        drop(self.work.take());
    }

    /// Close submissions, consume accepted completions and join every worker.
    /// Calling `stop` beforehand requests cancellation during this drain.
    pub fn drain(mut self) -> Result<Vec<ActivityCompletion<P>>, RuntimeError> {
        drop(self.work.take());
        let mut completions = Vec::with_capacity(self.outstanding.len());
        while !self.outstanding.is_empty() {
            if let Some(completion) = self.wait(MAX_COMPLETION_WAIT)? {
                completions.push(completion);
            }
        }
        self.join_all(None);
        Ok(completions)
    }

    pub(super) fn reap_finished(&mut self) {
        let mut index = 0;
        while index < self.workers.len() {
            if !self.workers[index].is_finished() {
                index += 1;
                continue;
            }
            if let Err(reason) = self.workers.swap_remove(index).join() {
                self.discard();
                self.join_all(Some(reason));
            }
        }
    }

    pub(super) fn channel_failure(&mut self) -> RuntimeError {
        self.discard();
        self.join_all(None);
        RuntimeError::InvalidOutput
    }

    fn discard(&mut self) {
        self.stop();
        drop(self.completed.take());
        self.outstanding.clear();
    }

    fn join_all(&mut self, mut first_panic: Option<PanicPayload>) {
        for worker in self.workers.drain(..) {
            if let Err(reason) = worker.join() {
                if first_panic.is_none() {
                    first_panic = Some(reason);
                }
            }
        }
        if let Some(reason) = first_panic {
            std::panic::resume_unwind(reason);
        }
    }
}

impl<P: Send> Drop for ActivityWorkerPool<'_, P> {
    fn drop(&mut self) {
        self.discard();
        self.join_all(None);
    }
}
