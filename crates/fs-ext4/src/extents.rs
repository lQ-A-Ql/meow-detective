use crate::format::{Ext4Extent, Ext4ExtentHeader};
use crate::Ext4Reader;
use evidence_core::filesystem::{fs_out_of_memory, invalid_fs_data, CatalogMemory, CatalogScratch};
use std::collections::HashSet;
use std::io;

impl Ext4Reader {
    pub(crate) fn read_extent_data(&self, i_block: &[u8], file_size: u64) -> io::Result<Vec<u8>> {
        self.validate_declared_size(file_size)?;
        let length = usize::try_from(file_size)
            .map_err(|_| fs_out_of_memory("ext4 file exceeds addressable memory"))?;
        self.read_extent_data_range(i_block, file_size, 0, length)
    }

    pub(crate) fn read_extent_data_range(
        &self,
        i_block: &[u8],
        file_size: u64,
        offset: u64,
        length: usize,
    ) -> io::Result<Vec<u8>> {
        self.read_extent_range_with_memory(
            i_block,
            file_size,
            offset,
            length,
            &mut CatalogMemory::new(&mut |_| Ok(()), &mut |_| Ok(None)),
        )
    }

    pub(crate) fn read_extent_range_with_memory(
        &self,
        i_block: &[u8],
        file_size: u64,
        offset: u64,
        length: usize,
        memory: &mut CatalogMemory<'_>,
    ) -> io::Result<Vec<u8>> {
        self.validate_declared_size(file_size)?;
        if i_block.len() < 12 || length == 0 || offset >= file_size {
            return Ok(Vec::new());
        }
        let range_end = offset.saturating_add(length as u64).min(file_size);
        let capacity = usize::try_from(range_end.saturating_sub(offset))
            .map_err(|_| fs_out_of_memory("ext4 range exceeds addressable memory"))?;
        let mut data = Vec::with_capacity(capacity);
        let mut next_offset = offset;
        let header = Ext4ExtentHeader::parse(i_block)?;
        if header.eh_depth == 0 {
            self.read_extent_leaves_range(i_block, offset, range_end, &mut next_offset, &mut data)?;
        } else {
            let mut walk = ExtentWalk::new(memory);
            self.walk_extent_tree_range(
                i_block,
                header.eh_depth,
                ExtentRange {
                    start: offset,
                    end: range_end,
                },
                &mut next_offset,
                &mut data,
                &mut walk,
            )?;
        }
        append_zeroes(&mut data, range_end.saturating_sub(next_offset))?;
        Ok(data)
    }

    fn read_extent_leaves_range(
        &self,
        node_data: &[u8],
        range_start: u64,
        range_end: u64,
        next_offset: &mut u64,
        data: &mut Vec<u8>,
    ) -> io::Result<()> {
        let header = Ext4ExtentHeader::parse(node_data)?;
        if header.eh_depth != 0 {
            return Err(invalid_fs_data(format!(
                "extent leaf node has depth {}",
                header.eh_depth
            )));
        }
        for record in extent_records(node_data, header.eh_entries) {
            let extent = Ext4Extent::parse(record)?;
            self.read_extent_range(extent, range_start, range_end, next_offset, data)?;
        }
        Ok(())
    }

    fn read_extent_range(
        &self,
        extent: Ext4Extent,
        range_start: u64,
        range_end: u64,
        next_offset: &mut u64,
        data: &mut Vec<u8>,
    ) -> io::Result<()> {
        let extent_start = extent.ee_block as u64 * self.block_size;
        let extent_end = extent_start.saturating_add(extent.block_count() as u64 * self.block_size);
        let overlap_start = extent_start.max(range_start);
        let overlap_end = extent_end.min(range_end);
        if overlap_start >= overlap_end {
            return Ok(());
        }
        if overlap_start < *next_offset {
            return Err(invalid_fs_data("overlapping or unordered ext4 extents"));
        }
        if *next_offset < overlap_start {
            append_zeroes(data, overlap_start - *next_offset)?;
        }
        let read_len = usize::try_from(overlap_end - overlap_start)
            .map_err(|_| fs_out_of_memory("ext4 extent range exceeds addressable memory"))?;
        if extent.is_unwritten() {
            append_zeroes(data, read_len as u64)?;
        } else {
            let start_block = ((extent.ee_start_hi as u64) << 32) | extent.ee_start_lo as u64;
            let physical_offset = self
                .block_to_offset(start_block)?
                .checked_add(overlap_start.saturating_sub(extent_start))
                .ok_or_else(|| invalid_fs_data("ext4 extent byte offset overflows"))?;
            data.extend_from_slice(&self.read_bytes_at(physical_offset, read_len)?);
        }
        *next_offset = overlap_end;
        Ok(())
    }

    fn walk_extent_tree_range(
        &self,
        node_data: &[u8],
        depth: u16,
        range: ExtentRange,
        next_offset: &mut u64,
        data: &mut Vec<u8>,
        walk: &mut ExtentWalk<'_, '_>,
    ) -> io::Result<()> {
        let header = Ext4ExtentHeader::parse(node_data)?;
        if header.eh_depth != depth {
            return Err(invalid_fs_data(format!(
                "extent tree depth {} does not match expected depth {}",
                header.eh_depth, depth
            )));
        }
        // Only one block and its borrowed index records per level are live.
        // The on-disk header parser bounds recursion to at most five levels.
        let _scratch = walk.memory.scratch(self.block_size as usize)?;
        for child in extent_records(node_data, header.eh_entries) {
            let low: [u8; 4] = child
                .get(4..8)
                .and_then(|bytes| bytes.try_into().ok())
                .ok_or_else(|| invalid_fs_data("truncated ext4 extent index record"))?;
            let high: [u8; 2] = child
                .get(8..10)
                .and_then(|bytes| bytes.try_into().ok())
                .ok_or_else(|| invalid_fs_data("truncated ext4 extent index record"))?;
            let child_block =
                u64::from(u32::from_le_bytes(low)) | (u64::from(u16::from_le_bytes(high)) << 32);
            walk.visit(child_block)?;
            let child_data = self.read_block(child_block)?;
            if depth == 1 {
                self.read_extent_leaves_range(
                    &child_data,
                    range.start,
                    range.end,
                    next_offset,
                    data,
                )?;
                continue;
            }
            self.walk_extent_tree_range(&child_data, depth - 1, range, next_offset, data, walk)?;
        }
        Ok(())
    }
}

struct ExtentWalk<'a, 'b> {
    memory: &'a mut CatalogMemory<'b>,
    visited: HashSet<u64>,
    visited_memory: CatalogScratch,
}

impl<'a, 'b> ExtentWalk<'a, 'b> {
    fn new(memory: &'a mut CatalogMemory<'b>) -> Self {
        Self {
            memory,
            visited: HashSet::new(),
            visited_memory: CatalogScratch::default(),
        }
    }

    fn visit(&mut self, block: u64) -> io::Result<()> {
        if self.visited.contains(&block) {
            return Err(invalid_fs_data(format!(
                "extent index block {block} is referenced more than once"
            )));
        }
        self.visited_memory
            .reserve_set(self.memory, &mut self.visited)?;
        self.visited.insert(block);
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct ExtentRange {
    start: u64,
    end: u64,
}

fn extent_records(data: &[u8], entries: u16) -> impl Iterator<Item = &[u8; 12]> {
    data[12..]
        .as_chunks::<12>()
        .0
        .iter()
        .take(usize::from(entries))
}

fn append_zeroes(data: &mut Vec<u8>, count: u64) -> io::Result<()> {
    let count = usize::try_from(count)
        .map_err(|_| fs_out_of_memory("ext4 sparse range exceeds addressable memory"))?;
    let new_len = data
        .len()
        .checked_add(count)
        .ok_or_else(|| fs_out_of_memory("ext4 sparse range exceeds addressable memory"))?;
    data.resize(new_len, 0);
    Ok(())
}
