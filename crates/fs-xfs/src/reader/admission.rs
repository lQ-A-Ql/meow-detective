use super::{
    CatalogMemoryHold, XfsReader, INODE_CORE_SIZE_V3, MAX_BLOCK_SIZE, MAX_DIRECTORY_SCAN_BYTES,
    MIN_BLOCK_SIZE,
};
use evidence_core::filesystem::{fs_out_of_memory, invalid_fs_data};
use std::io;

/// Distinguishes required directory scratch from growable entry storage and optional caches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XfsMemoryPurpose {
    DirBlockScratch,
    DirEntriesGrow,
    InodeCache,
    LocatorCache,
}

impl XfsReader {
    pub fn with_catalog_reservation(
        mut self,
        reserve: impl Fn(XfsMemoryPurpose, usize) -> io::Result<Option<CatalogMemoryHold>>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        self.catalog_reserve = Some(Box::new(reserve));
        self
    }

    pub(crate) fn directory_block_scratch_bytes(bytes: usize) -> usize {
        let slots = bytes / 16;
        4 * bytes + 2 * slots * std::mem::size_of::<crate::directory::XfsDirectoryEntry>()
    }

    /// Deterministic upper bound for one directory-block scratch reservation on this geometry.
    pub fn directory_block_scratch_bound(&self) -> io::Result<usize> {
        let dir_block_fsblocks = self.directory_block_fsblocks()?.max(1);
        let dir_block_bytes = dir_block_fsblocks
            .checked_mul(self.block_size)
            .ok_or_else(|| fs_out_of_memory("XFS directory block exceeds addressable memory"))?;
        if dir_block_bytes > MAX_DIRECTORY_SCAN_BYTES {
            return Err(invalid_fs_data(format!(
                "XFS directory block exceeds the {MAX_DIRECTORY_SCAN_BYTES} byte limit"
            )));
        }
        let bytes = usize::try_from(dir_block_bytes)
            .map_err(|_| fs_out_of_memory("XFS directory block exceeds addressable memory"))?;
        Ok(Self::directory_block_scratch_bytes(bytes))
    }

    pub(crate) fn reserve_catalog_memory(
        &self,
        purpose: XfsMemoryPurpose,
        bytes: usize,
    ) -> io::Result<Option<CatalogMemoryHold>> {
        match &self.catalog_reserve {
            Some(reserve) => reserve(purpose, bytes),
            None => Ok(None),
        }
    }
}

pub(super) fn validate_geometry(
    block_size: u64,
    dblocks: u64,
    ag_count: u32,
    inode_size: u16,
) -> io::Result<()> {
    if !(MIN_BLOCK_SIZE..=MAX_BLOCK_SIZE).contains(&block_size) || !block_size.is_power_of_two() {
        return Err(invalid_fs_data(format!(
            "invalid XFS block size {block_size} (need a power of two in {MIN_BLOCK_SIZE}..={MAX_BLOCK_SIZE})"
        )));
    }
    if dblocks == 0 || ag_count == 0 {
        return Err(invalid_fs_data("invalid XFS superblock geometry"));
    }
    if !inode_size.is_power_of_two()
        || inode_size < INODE_CORE_SIZE_V3 as u16
        || u64::from(inode_size) > block_size
    {
        return Err(invalid_fs_data(format!(
            "invalid XFS inode size {inode_size} (need a power of two in {INODE_CORE_SIZE_V3}..={block_size})"
        )));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/admission.rs"]
mod tests;
