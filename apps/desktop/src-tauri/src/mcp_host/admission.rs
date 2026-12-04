use std::sync::{Arc, Mutex};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;
use transport::CommandError;

#[derive(Default)]
pub(super) struct Admission {
    pending: Mutex<u32>,
}

struct Waiting {
    admission: Arc<Admission>,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut pending = self
            .admission
            .pending
            .lock()
            .expect("MCP admission lock poisoned");
        *pending -= 1;
    }
}

impl Admission {
    pub(super) fn pending_total(&self) -> u32 {
        *self.pending.lock().expect("MCP admission lock poisoned")
    }

    pub(super) async fn acquire(
        self: &Arc<Self>,
        requests: Arc<Semaphore>,
        cancel: &CancellationToken,
    ) -> Result<OwnedSemaphorePermit, CommandError> {
        if cancel.is_cancelled() {
            return Err(CommandError::cancelled("MCP 请求已取消"));
        }
        if let Ok(permit) = requests.clone().try_acquire_owned() {
            return Ok(permit);
        }
        let waiting = {
            let mut pending = self
                .pending
                .lock()
                .map_err(|_| CommandError::internal("MCP 队列不可用"))?;
            if *pending >= 16 {
                return Err(CommandError::conflict("MCP 请求队列已满"));
            }
            *pending += 1;
            Waiting {
                admission: self.clone(),
            }
        };
        let permit = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(CommandError::cancelled("MCP 请求已取消")),
            result = tokio::time::timeout(std::time::Duration::from_secs(5), requests.acquire_owned()) => {
                result.map_err(|_| CommandError::timeout("MCP 请求排队超时"))?
                    .map_err(|_| CommandError::internal("MCP 队列不可用"))
            }
        };
        drop(waiting);
        permit
    }
}

#[cfg(test)]
#[path = "../../tests/unit/mcp_host/admission.rs"]
mod tests;
