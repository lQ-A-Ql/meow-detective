use super::{CatalogMemoryHold, XfsReader, INODE_CORE_SIZE_V3, MAX_BLOCK_SIZE, MIN_BLOCK_SIZE};
use evidence_core::filesystem::invalid_fs_data;
use std::io;

impl XfsReader {
    pub fn with_catalog_reservation(
        mut self,
        reserve: impl Fn(usize) -> io::Result<Option<CatalogMemoryHold>> + Send + Sync + 'static,
    ) -> Self {
        self.catalog_reserve = Some(Box::new(reserve));
        self
    }

    pub(crate) fn reserve_catalog_memory(
        &self,
        bytes: usize,
    ) -> io::Result<Option<CatalogMemoryHold>> {
        match &self.catalog_reserve {
            Some(reserve) => reserve(bytes),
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
