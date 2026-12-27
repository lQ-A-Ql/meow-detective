use std::path::Path;
use std::sync::Arc;

use evidence_emulation::CowDisk;
use thiserror::Error;

#[derive(Debug, Error)]
pub(crate) enum EmulationBackendError {
    #[error("evidence emulation is unsupported on this platform")]
    #[cfg(not(windows))]
    UnsupportedPlatform,
    #[error("emulation mount point is invalid: {0}")]
    InvalidMountPoint(String),
    #[error("emulation mount backend failed: {0}")]
    Backend(String),
    #[error("emulation mount backend startup timed out")]
    StartupTimeout,
}

#[cfg(windows)]
impl From<dokan_adapter::DokanError> for EmulationBackendError {
    fn from(error: dokan_adapter::DokanError) -> Self {
        match error {
            dokan_adapter::DokanError::InvalidMountPoint(reason) => Self::InvalidMountPoint(reason),
            dokan_adapter::DokanError::Backend(reason) => Self::Backend(reason),
            dokan_adapter::DokanError::StartupTimeout => Self::StartupTimeout,
        }
    }
}

pub(crate) struct EmulationBackendHandle {
    #[cfg(windows)]
    inner: dokan_adapter::DokanMount,
}

impl EmulationBackendHandle {
    #[cfg(windows)]
    pub(crate) fn poll_exit(&self) -> Result<Option<String>, EmulationBackendError> {
        self.inner.poll_exit().map_err(Into::into)
    }

    #[cfg(not(windows))]
    pub(crate) fn poll_exit(&self) -> Result<Option<String>, EmulationBackendError> {
        let _ = self;
        Err(EmulationBackendError::UnsupportedPlatform)
    }

    #[cfg(windows)]
    pub(crate) fn stop(&self) -> Result<(), EmulationBackendError> {
        self.inner.stop().map_err(Into::into)
    }

    #[cfg(not(windows))]
    pub(crate) fn stop(&self) -> Result<(), EmulationBackendError> {
        let _ = self;
        Err(EmulationBackendError::UnsupportedPlatform)
    }
}

#[cfg(windows)]
pub(crate) fn start(
    disk: Arc<CowDisk>,
    session_root: &Path,
    mount_point: &Path,
) -> Result<EmulationBackendHandle, EmulationBackendError> {
    let inner = dokan_adapter::mount_extent(disk, session_root, mount_point)?;
    Ok(EmulationBackendHandle { inner })
}

#[cfg(not(windows))]
pub(crate) fn start(
    disk: Arc<CowDisk>,
    session_root: &Path,
    mount_point: &Path,
) -> Result<EmulationBackendHandle, EmulationBackendError> {
    let _ = (disk, session_root, mount_point);
    Err(EmulationBackendError::UnsupportedPlatform)
}
