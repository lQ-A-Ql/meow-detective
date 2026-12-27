use std::sync::{mpsc, Arc, Mutex, Once, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use dokan::{FileSystemHandler, FileSystemMounter, MountFlags, MountOptions, OperationResult};
use widestring::{U16CStr, U16CString};
use winapi::shared::ntstatus::{STATUS_CANCELLED, STATUS_INTERNAL_ERROR};

use crate::DokanError;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) fn initialize() {
    static INITIALIZE: Once = Once::new();
    INITIALIZE.call_once(dokan::init);
}

enum StartupEvent {
    Mounted(U16CString),
    Failed(String),
}

pub(crate) struct MountPublication {
    sender: Mutex<Option<mpsc::SyncSender<StartupEvent>>>,
    abandoned: OnceLock<U16CString>,
}

impl MountPublication {
    fn new(sender: mpsc::SyncSender<StartupEvent>) -> Self {
        Self {
            sender: Mutex::new(Some(sender)),
            abandoned: OnceLock::new(),
        }
    }

    pub(crate) fn publish(&self, mount_point: &U16CStr) -> OperationResult<()> {
        let sender = self
            .sender
            .lock()
            .map_err(|_| STATUS_INTERNAL_ERROR)?
            .take();
        if let Some(sender) = sender {
            sender
                .send(StartupEvent::Mounted(mount_point.to_owned()))
                .map_err(|_| {
                    self.abandoned.get_or_init(|| mount_point.to_owned());
                    STATUS_CANCELLED
                })?;
        }
        Ok(())
    }
}

pub struct DokanMount {
    mount_point: U16CString,
    join_handle: Mutex<Option<JoinHandle<Result<(), DokanError>>>>,
}

impl DokanMount {
    pub fn mount_point(&self) -> String {
        self.mount_point
            .to_string_lossy()
            .trim_end_matches('\\')
            .to_owned()
    }

    pub fn poll_exit(&self) -> Result<Option<String>, DokanError> {
        let mut handle = self.join_handle.lock().map_err(|_| lock_error())?;
        let Some(worker) = handle.as_ref() else {
            return Ok(Some("Dokan mount worker is no longer active".into()));
        };
        if !worker.is_finished() {
            return Ok(None);
        }
        let worker = handle.take().ok_or_else(lock_error)?;
        Ok(Some(match worker.join() {
            Ok(Ok(())) => "Dokan mount worker exited unexpectedly".into(),
            Ok(Err(error)) => error.to_string(),
            Err(_) => "Dokan mount worker panicked".into(),
        }))
    }

    pub fn stop(&self) -> Result<(), DokanError> {
        let Some(worker) = self.join_handle.lock().map_err(|_| lock_error())?.take() else {
            return Ok(());
        };
        if !worker.is_finished() && !dokan::unmount(&self.mount_point) {
            *self.join_handle.lock().map_err(|_| lock_error())? = Some(worker);
            return Err(DokanError::Backend(
                "Dokan rejected the unmount request".into(),
            ));
        }
        worker
            .join()
            .map_err(|_| DokanError::Backend("mount thread panicked".into()))?
    }
}

fn lock_error() -> DokanError {
    DokanError::Backend("mount thread lock is poisoned".into())
}

impl Drop for DokanMount {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

pub(crate) fn start<H>(
    name: &str,
    mount_point: U16CString,
    flags: MountFlags,
    create: impl FnOnce(Arc<MountPublication>) -> H + Send + 'static,
) -> Result<DokanMount, DokanError>
where
    H: for<'a> FileSystemHandler<'a, 'a> + 'static,
{
    // A rendezvous prevents a late Mounted event from publishing an abandoned drive.
    let (ready, receiver) = mpsc::sync_channel(0);
    let worker = thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let publication = Arc::new(MountPublication::new(ready.clone()));
            let handler = create(publication.clone());
            let options = MountOptions {
                flags,
                timeout: STARTUP_TIMEOUT,
                allocation_unit_size: 4096,
                sector_size: 512,
                ..MountOptions::default()
            };
            let mut mounter = FileSystemMounter::new(&handler, &mount_point, &options);
            let mounted = mounter.mount().map_err(|error| {
                let message = error.to_string();
                let _ = ready.send(StartupEvent::Failed(message.clone()));
                DokanError::Backend(message)
            })?;
            // Dokan ignores the Mounted callback's status. A timed-out caller no
            // longer owns this mount, so remove the actual point before waiting.
            if let Some(point) = publication.abandoned.get() {
                if !dokan::unmount(point) {
                    tracing::error!("Dokan rejected unmount after startup timeout");
                }
            }
            drop(mounted);
            Ok(())
        })
        .map_err(|error| DokanError::Backend(error.to_string()))?;
    match receiver.recv_timeout(STARTUP_TIMEOUT) {
        Ok(StartupEvent::Mounted(actual)) => Ok(DokanMount {
            mount_point: actual,
            join_handle: Mutex::new(Some(worker)),
        }),
        Ok(StartupEvent::Failed(error)) => {
            let _ = worker.join();
            Err(DokanError::Backend(error))
        }
        Err(mpsc::RecvTimeoutError::Timeout) => Err(DokanError::StartupTimeout),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(DokanError::Backend(
            "mount thread exited before publication".into(),
        )),
    }
}

#[cfg(test)]
#[path = "../tests/unit/lifecycle.rs"]
mod tests;
