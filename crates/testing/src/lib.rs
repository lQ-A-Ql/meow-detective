//! Test builders and fixtures for forensics workbench.
//!
//! Keep default fixtures tiny and committed so `cargo test` never depends on a
//! private workstation image.

pub mod builders;
pub mod ewf;
pub mod fixtures;
pub mod ntfs;
#[cfg(windows)]
pub mod plugin_fixtures;
