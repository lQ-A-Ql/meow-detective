//! NTFS path resolution and preview helpers.

use crate::directory::DirEntry;
use crate::file_not_found;
use evidence_core::filesystem::{path_components, CatalogMemory};
use std::io;

impl crate::NtfsReader {
    /// Create a lightweight preview handle for a file path.
    ///
    /// Unlike [`FileSystemReader::open_file`], the handle reads requested ranges
    /// directly from resident data or NTFS data runs and does not materialize the
    /// whole file for non-resident files.
    pub fn preview_file(&self, path: &str) -> io::Result<crate::NtfsPreviewFile<'_>> {
        let inode = match crate::utils::mft_inode_from_path(path) {
            Some(inode) => inode,
            None => self
                .resolve_file_path(path)?
                .ok_or_else(|| file_not_found(path))?,
        };
        Ok(crate::NtfsPreviewFile {
            reader: self,
            inode,
        })
    }

    /// Create a lightweight preview handle from an MFT inode.
    pub fn preview_file_by_inode(&self, inode: u64) -> crate::NtfsPreviewFile<'_> {
        crate::NtfsPreviewFile {
            reader: self,
            inode,
        }
    }

    /// Read a file range by path without materializing the full file.
    pub fn read_file_range(&self, path: &str, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        self.preview_file(path)?.read_range(offset, length)
    }

    /// Read a file range by MFT inode without materializing the full file.
    pub fn read_file_range_by_inode(
        &self,
        inode: u64,
        offset: u64,
        length: usize,
    ) -> io::Result<Vec<u8>> {
        self.preview_file_by_inode(inode).read_range(offset, length)
    }

    /// Resolve a file path: walk parent directories, then find the file
    /// in the final directory. Returns file MFT inode, or None if not found.
    pub(crate) fn resolve_file_path(&self, path: &str) -> io::Result<Option<u64>> {
        let components = path_components(path);
        let (parent_dirs, file_name) = match components.split_last() {
            Some((file, dirs)) => (dirs, *file),
            None => return Ok(None),
        };

        let mut current_inode = 5u64;
        for dir in parent_dirs {
            let children = self.list_dir_by_inode(current_inode)?;
            let found = children
                .iter()
                .find(|e: &&DirEntry| e.node.name.eq_ignore_ascii_case(dir) && e.node.is_dir);
            match found {
                Some(entry) => current_inode = entry.mft_ref,
                None => {
                    tracing::warn!(
                        path = %path,
                        missing_component = %dir,
                        parent_inode = %current_inode,
                        "NTFS path resolution: directory not found in parent INDX"
                    );
                    return Ok(None);
                }
            }
        }

        let children = self.list_dir_by_inode(current_inode)?;
        let result = children
            .iter()
            .find(|e| e.node.name.eq_ignore_ascii_case(file_name) && !e.node.is_dir)
            .map(|e| e.mft_ref);
        if result.is_none() {
            tracing::warn!(
                path = %path,
                missing_file = %file_name,
                parent_inode = %current_inode,
                children_count = %children.len(),
                "NTFS path resolution: file not found in parent INDX"
            );
        }
        Ok(result)
    }

    /// Resolve a path from root, walking top-down through directory INDX entries.
    /// Returns the MFT inode of the final component, or None if not found.
    pub(crate) fn resolve_path(&self, path: &str) -> io::Result<Option<u64>> {
        self.resolve_path_metered(
            path,
            &mut CatalogMemory::new(&mut |_| Ok(()), &mut |_| Ok(None)),
        )
    }

    pub(crate) fn resolve_path_metered(
        &self,
        path: &str,
        memory: &mut CatalogMemory<'_>,
    ) -> io::Result<Option<u64>> {
        let components = path_components(path);
        if components.is_empty() {
            return Ok(Some(5));
        }
        let mut current_inode = 5u64;
        let mut remaining = &components[..];
        while let Some((target, rest)) = remaining.split_first() {
            let (children, holds) = self.list_dir_metered(current_inode, memory)?;
            let found = children
                .iter()
                .find(|e| e.node.name.eq_ignore_ascii_case(target) && e.node.is_dir)
                .map(|entry| entry.mft_ref);
            drop(children);
            drop(holds);
            match found {
                Some(inode) => {
                    current_inode = inode;
                    remaining = rest;
                }
                None => return Ok(None),
            }
        }
        Ok(Some(current_inode))
    }
}
