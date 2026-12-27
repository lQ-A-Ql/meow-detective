use evidence_mount::MountSession;
use thiserror::Error;

#[derive(Debug, Error)]
pub(crate) enum MountBackendError {
    #[error("read-only logical mounts are unsupported on this platform")]
    #[cfg(not(windows))]
    UnsupportedPlatform,
    #[error("mount point is invalid: {0}")]
    InvalidMountPoint(String),
    #[error("mount backend failed: {0}")]
    Backend(String),
    #[error("mount backend startup timed out")]
    StartupTimeout,
}

#[cfg(windows)]
impl From<dokan_adapter::DokanError> for MountBackendError {
    fn from(error: dokan_adapter::DokanError) -> Self {
        match error {
            dokan_adapter::DokanError::InvalidMountPoint(reason) => Self::InvalidMountPoint(reason),
            dokan_adapter::DokanError::Backend(reason) => Self::Backend(reason),
            dokan_adapter::DokanError::StartupTimeout => Self::StartupTimeout,
        }
    }
}

pub(crate) struct BackendHandle {
    #[cfg(windows)]
    inner: dokan_adapter::DokanMount,
}

impl BackendHandle {
    #[cfg(windows)]
    pub(crate) fn poll_exit(&self) -> Result<Option<String>, MountBackendError> {
        self.inner.poll_exit().map_err(Into::into)
    }

    #[cfg(not(windows))]
    pub(crate) fn poll_exit(&self) -> Result<Option<String>, MountBackendError> {
        let _ = self;
        Err(MountBackendError::UnsupportedPlatform)
    }

    #[cfg(windows)]
    pub(crate) fn stop(&self) -> Result<(), MountBackendError> {
        self.inner.stop().map_err(Into::into)
    }

    #[cfg(not(windows))]
    pub(crate) fn stop(&self) -> Result<(), MountBackendError> {
        let _ = self;
        Err(MountBackendError::UnsupportedPlatform)
    }

    #[cfg(windows)]
    pub(crate) fn mount_point(&self) -> String {
        self.inner.mount_point()
    }
}

#[cfg(windows)]
pub(crate) fn start(
    session: MountSession,
    requested_mount_point: Option<&str>,
) -> Result<BackendHandle, MountBackendError> {
    let inner = dokan_adapter::mount_logical(session, requested_mount_point)?;
    Ok(BackendHandle { inner })
}

#[cfg(not(windows))]
pub(crate) fn start(
    session: MountSession,
    requested_mount_point: Option<&str>,
) -> Result<BackendHandle, MountBackendError> {
    let _ = (session, requested_mount_point);
    Err(MountBackendError::UnsupportedPlatform)
}
