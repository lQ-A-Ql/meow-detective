//! Platform wrappers backed by `windows-sys` with RAII resource management.

#[cfg(windows)]
mod credentials;
#[cfg(windows)]
mod dacl;
mod dialog;

pub use dialog::show_error_message_box;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialPlatformError {
    BlobTooLarge,
    NullBlob,
    OsError(i32),
}

#[cfg(windows)]
pub use credentials::{
    delete_generic_credential, read_generic_credential, write_generic_credential,
};
#[cfg(windows)]
pub use dacl::restrict_file_to_current_user;

#[cfg(not(windows))]
pub fn restrict_file_to_current_user(_path: &std::path::Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(windows)]
pub fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Returns `true` when `error` is a transient Windows filesystem lock/sharing error.
#[cfg(windows)]
pub fn is_transient_windows_fs_error(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::PermissionDenied
            | std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::WouldBlock
    ) || matches!(error.raw_os_error(), Some(5 | 32 | 33 | 145))
}

/// Removes a directory tree, retrying with linear backoff for transient locks.
pub fn remove_dir_all_with_retry(path: &std::path::Path, attempts: usize) -> std::io::Result<()> {
    let mut last_error = None;
    for attempt in 0..attempts {
        if !path.try_exists()? {
            return Ok(());
        }
        match std::fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(error) => last_error = Some(error),
        }
        if attempt + 1 < attempts {
            std::thread::sleep(std::time::Duration::from_millis(200 * (attempt as u64 + 1)));
        }
    }
    Err(last_error.unwrap_or_else(|| std::io::Error::other("directory cleanup was not attempted")))
}
