//! Platform-specific security helpers delegated to `infrastructure::windows_platform`.

pub use infrastructure::windows_platform::restrict_file_to_current_user;

#[cfg(test)]
#[path = "../tests/unit/platform_security.rs"]
mod tests;
