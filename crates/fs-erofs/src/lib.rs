//! Read-only EROFS access for Android evidence sources.

mod checksum;
mod chunk;
mod compression;
mod directory;
mod error;
mod file;
mod filesystem;
mod inode;
mod io;
mod reader;
mod superblock;

pub use error::{ErofsError, Result};
pub use reader::ErofsReader;
pub use superblock::ErofsSuperblock;

pub const EROFS_MAGIC: u32 = 0xe0f5_e1e2;
pub const EROFS_BLOCK_SIZE: usize = 4096;

pub(crate) fn align_up(value: u64, alignment: u64, context: &'static str) -> Result<u64> {
    value
        .checked_add(alignment - 1)
        .map(|sum| sum / alignment * alignment)
        .ok_or_else(|| ErofsError::Invalid(format!("{context} overflows")))
}
