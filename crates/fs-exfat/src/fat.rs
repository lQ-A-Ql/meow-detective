//! exFAT File Allocation Table (FAT) operations.
//!
//! The FAT is a singly-linked list of cluster indices that describes
//! cluster chains in the Cluster Heap.

use crate::types::*;
use evidence_core::filesystem::invalid_fs_data;
use std::io;

/// Result of reading a FAT entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FatEntry {
    /// Free cluster (can be allocated)
    Free,
    /// Next cluster in the chain
    Cluster(u32),
    /// End of chain marker
    EndOfChain,
    /// Bad cluster (media error)
    BadCluster,
    /// Reserved or otherwise invalid FAT marker.
    Reserved(u32),
}

impl FatEntry {
    /// Parse a raw FAT entry value.
    pub fn from_raw(value: u32) -> Self {
        match value {
            FREE_CLUSTER => FatEntry::Free,
            BAD_CLUSTER => FatEntry::BadCluster,
            e if e >= 0xFFFF_FFF8 => FatEntry::EndOfChain,
            e if e == 1 || (0xFFFF_FFF0..=0xFFFF_FFF6).contains(&e) => FatEntry::Reserved(e),
            e if e >= MIN_CLUSTER => FatEntry::Cluster(e),
            _ => FatEntry::Free, // Treat invalid low values as free
        }
    }
}

/// Helper to read FAT entries from a volume.
pub struct FatReader {
    fat_offset: u64,
}

impl FatReader {
    /// Create a new FAT reader.
    ///
    /// `fat_offset` is the byte offset of the FAT from the start of the volume.
    pub fn new(fat_offset: u64, _bytes_per_sector: u32) -> Self {
        Self { fat_offset }
    }

    /// Get the byte offset of a FAT entry for a given cluster.
    pub fn entry_offset(&self, cluster: u32) -> u64 {
        self.fat_offset + (cluster as u64 * 4)
    }

    /// Parse a FAT entry from raw bytes.
    pub fn parse_entry(data: &[u8; 4]) -> FatEntry {
        let value = u32::from_le_bytes(*data);
        FatEntry::from_raw(value)
    }
}

/// Walk a cluster chain with an optional maximum chain length.
pub(crate) fn visit_cluster_chain<F>(
    start_cluster: u32,
    max_clusters: Option<usize>,
    memory: &mut evidence_core::filesystem::CatalogMemory<'_>,
    read_fat_entry: F,
    mut visit: impl FnMut(u32, &mut evidence_core::filesystem::CatalogMemory<'_>) -> io::Result<()>,
) -> io::Result<()>
where
    F: Fn(u32) -> io::Result<FatEntry>,
{
    if start_cluster < MIN_CLUSTER {
        return Ok(());
    }

    let mut count = 0;
    let mut current = start_cluster;
    let mut scratch = evidence_core::filesystem::CatalogScratch::default();
    let mut visited = std::collections::HashSet::new();

    loop {
        if let Some(max) = max_clusters {
            if count >= max {
                return Err(invalid_fs_data(format!(
                    "cluster chain exceeds declared cluster count ({})",
                    max
                )));
            }
        }

        // Cycle detection
        scratch.reserve_set(memory, &mut visited)?;
        if !visited.insert(current) {
            return Err(invalid_fs_data(format!(
                "cycle detected in cluster chain at cluster {}",
                current
            )));
        }

        visit(current, memory)?;
        count += 1;

        let entry = read_fat_entry(current)?;

        match entry {
            FatEntry::EndOfChain => break,
            FatEntry::Free => {
                return Err(invalid_fs_data(format!(
                    "unexpected free cluster {} in chain starting at {}",
                    current, start_cluster
                )));
            }
            FatEntry::Cluster(next) => {
                // Cycle detection: if next is already visited, it's a cycle
                if visited.contains(&next) {
                    return Err(invalid_fs_data(format!(
                        "cycle detected in cluster chain: cluster {} points to already-visited cluster {}",
                        current, next
                    )));
                }
                current = next;
            }
            FatEntry::BadCluster => {
                return Err(invalid_fs_data(format!(
                    "bad cluster marker in chain starting at {} after cluster {}",
                    start_cluster, current
                )));
            }
            FatEntry::Reserved(value) => {
                return Err(invalid_fs_data(format!(
                    "reserved FAT marker {value:#010x} in chain starting at {}",
                    start_cluster
                )));
            }
        }

        // Sanity check: limit chain length to prevent infinite loops
        if count > 100_000_000 {
            return Err(invalid_fs_data("cluster chain too long (>100M clusters)"));
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/fat.rs"]
mod tests;
