use std::mem::size_of;

use super::{
    add_logical_blocks, MetadataAdmission, ParsedChunks, ParsedEntry, Result, SparseImage,
    SparseImageError,
};

impl SparseImage {
    pub fn metadata_bytes(&self) -> u64 {
        size_of::<Self>() as u64 + allocated_bytes(&self.chunks) + allocated_bytes(&self.checksums)
    }
}

impl ParsedChunks {
    pub(super) fn push(
        &mut self,
        entry: ParsedEntry,
        blocks: u32,
        total_blocks: u32,
        index: u32,
        admission: &mut MetadataAdmission<'_>,
    ) -> Result<()> {
        match entry {
            ParsedEntry::Data(chunk) => {
                add_logical_blocks(&mut self.logical_blocks, blocks, total_blocks, index)?;
                push(
                    &mut self.chunks,
                    allocated_bytes(&self.checksums),
                    chunk,
                    admission,
                )
            }
            ParsedEntry::Checksum(checksum) => push(
                &mut self.checksums,
                allocated_bytes(&self.chunks),
                checksum,
                admission,
            ),
        }
    }
}

fn allocated_bytes<Entry>(entries: &Vec<Entry>) -> u64 {
    (entries.capacity() * size_of::<Entry>()) as u64
}

fn push<Entry>(
    entries: &mut Vec<Entry>,
    other_bytes: u64,
    value: Entry,
    admission: &mut MetadataAdmission<'_>,
) -> Result<()> {
    if entries.len() == entries.capacity() {
        let limit = admission.limit;
        let fixed = (size_of::<SparseImage>() as u64).saturating_add(other_bytes);
        let entry_bytes = size_of::<Entry>() as u64;
        let available = limit.saturating_sub(fixed) / entry_bytes;
        let required = fixed.saturating_add((entries.len() as u64 + 1) * entry_bytes);
        if entries.len() as u64 >= available {
            return Err(SparseImageError::MetadataLimit { required, limit });
        }
        let capacity = entries.capacity().saturating_mul(2).max(4);
        let capacity = (capacity as u64).min(available) as usize;
        let total = fixed + capacity as u64 * entry_bytes;
        let _overlap = (admission.grow)(total, allocated_bytes(entries))?;
        entries
            .try_reserve_exact(capacity - entries.len())
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::OutOfMemory, error))?;
    }
    entries.push(value);
    Ok(())
}
