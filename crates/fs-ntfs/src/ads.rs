//! NTFS Alternate Data Streams (ADS).
//!
//! Enumerates and reads named `$DATA` attributes using the shared
//! attribute-list and extent-resolution pipeline so external
//! `$ATTRIBUTE_LIST` records, sparse/compressed runs, and valid-data lengths
//! behave consistently with normal file reads.

use crate::attribute::{
    data_extents_declared_size, data_extents_logical_size, DataAttributeExtent,
};
use crate::{NtfsReader, ATTR_TYPE_DATA};
use std::io;

/// A single alternate data stream entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdsEntry {
    /// Name of the stream (e.g. "Zone.Identifier").
    pub name: String,
    /// Logical size of the stream content in bytes.
    pub size: u64,
    /// Allocated size of the stream on disk (cluster-aligned).
    pub allocated_size: u64,
}

/// Enumerate alternate (named) data streams for the file at `path`.
///
/// Returns an empty `Vec` if the path does not exist, is a directory, or
/// has no named `$DATA` attributes.
pub fn list_alternate_streams(reader: &NtfsReader, path: &str) -> io::Result<Vec<AdsEntry>> {
    let inode = match reader.resolve_file_path(path)? {
        Some(inode) => inode,
        None => return Ok(Vec::new()),
    };
    reader.list_ads_by_inode(inode)
}

/// Read the content of a single alternate data stream.
///
/// Returns an empty `Vec` if the stream is not found.
pub fn read_alternate_stream(
    reader: &NtfsReader,
    path: &str,
    stream_name: &str,
) -> io::Result<Vec<u8>> {
    let inode = match reader.resolve_file_path(path)? {
        Some(inode) => inode,
        None => return Ok(Vec::new()),
    };
    reader.read_ads_by_inode(inode, stream_name)
}

impl NtfsReader {
    /// List all alternate (named) `$DATA` streams for a file by MFT inode.
    pub fn list_ads_by_inode(&self, inode: u64) -> io::Result<Vec<AdsEntry>> {
        let rec = self.read_mft_record(inode)?;
        if rec.len() < 0x18 || &rec[..4] != b"FILE" {
            return Ok(Vec::new());
        }
        self.map_named_data_streams(inode, &rec, usize::MAX, |name, extents| {
            self.ads_entry(name, extents)
        })
    }

    pub(crate) fn ads_entry(
        &self,
        name: String,
        extents: &[DataAttributeExtent],
    ) -> io::Result<AdsEntry> {
        Ok(AdsEntry {
            name,
            size: data_extents_declared_size(extents, self.cluster_size)?,
            allocated_size: stream_allocated_size(extents, self.cluster_size)?,
        })
    }

    /// Read the content of a named `$DATA` stream by MFT inode and stream name.
    pub fn read_ads_by_inode(&self, inode: u64, stream_name: &str) -> io::Result<Vec<u8>> {
        let extents = self.ads_extents(inode, stream_name)?;
        self.read_data_extents_to_vec(&extents)
    }

    /// Read a bounded byte range of a named `$DATA` stream by MFT inode.
    pub fn read_ads_range_by_inode(
        &self,
        inode: u64,
        stream_name: &str,
        offset: u64,
        length: usize,
    ) -> io::Result<Vec<u8>> {
        if length == 0 {
            return Ok(Vec::new());
        }
        let extents = self.ads_extents(inode, stream_name)?;
        self.read_data_extents_range(&extents, offset, length)
    }

    fn ads_extents(&self, inode: u64, stream_name: &str) -> io::Result<Vec<DataAttributeExtent>> {
        let rec = self.read_mft_record(inode)?;
        if rec.len() < 0x18 || &rec[..4] != b"FILE" {
            return Ok(Vec::new());
        }
        self.collect_attribute_extents_from_base(inode, &rec, ATTR_TYPE_DATA, Some(stream_name))
    }
}

fn stream_allocated_size(extents: &[DataAttributeExtent], cluster_size: u64) -> io::Result<u64> {
    for extent in extents {
        match extent {
            DataAttributeExtent::Resident { data } => {
                return u64::try_from(data.len())
                    .map_err(|_| crate::invalid_fs_data("resident ADS length overflow"));
            }
            DataAttributeExtent::NonResident {
                lowest_vcn: 0,
                allocated_size,
                ..
            } => return Ok(*allocated_size),
            DataAttributeExtent::NonResident { .. } => {}
        }
    }
    data_extents_logical_size(extents, cluster_size)
}

#[cfg(test)]
#[path = "../tests/unit/ads.rs"]
mod tests;
