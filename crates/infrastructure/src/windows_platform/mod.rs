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
pub(crate) fn wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
