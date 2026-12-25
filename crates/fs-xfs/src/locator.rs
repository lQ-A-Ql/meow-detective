use std::collections::HashMap;
use std::io;

use evidence_core::filesystem::{
    invalid_fs_data, unix_path_components, FileSystemDirectoryLocator, FileSystemFileLocator,
};

use crate::{reader::CachedLocator, XfsReader};

const MAX_DIRECTORY_PATH_CACHE_ENTRIES: usize = 100_000;
const MAX_FILE_PATH_CACHE_ENTRIES: usize = 150_000;

impl XfsReader {
    pub(crate) fn exported_directory_locators(&self) -> Vec<FileSystemDirectoryLocator> {
        export_locators(&self.directory_path_cache.borrow(), true)
            .into_iter()
            .map(|(path, locator)| FileSystemDirectoryLocator { path, locator })
            .collect()
    }

    pub(crate) fn exported_file_locators(&self) -> Vec<FileSystemFileLocator> {
        export_locators(&self.file_path_cache.borrow(), false)
            .into_iter()
            .map(|(path, locator)| FileSystemFileLocator { path, locator })
            .collect()
    }

    pub(crate) fn seed_persisted_directory_locators(
        &self,
        locators: &[FileSystemDirectoryLocator],
    ) -> io::Result<()> {
        let parsed = parse_locators(
            locators
                .iter()
                .map(|locator| (&locator.path, &locator.locator)),
            MAX_DIRECTORY_PATH_CACHE_ENTRIES.saturating_sub(1),
            "directory",
        )?;
        let mut cache = self.directory_path_cache.borrow_mut();
        for (path, inode) in parsed {
            if !cache.contains_key(&path) {
                self.cache_path(
                    &mut cache,
                    path,
                    inode,
                    true,
                    MAX_DIRECTORY_PATH_CACHE_ENTRIES,
                );
            }
        }
        Ok(())
    }

    pub(crate) fn seed_persisted_file_locators(
        &self,
        locators: &[FileSystemFileLocator],
    ) -> io::Result<()> {
        let parsed = parse_locators(
            locators
                .iter()
                .map(|locator| (&locator.path, &locator.locator)),
            MAX_FILE_PATH_CACHE_ENTRIES,
            "file",
        )?;
        let mut cache = self.file_path_cache.borrow_mut();
        for (path, inode) in parsed {
            if !cache.contains_key(&path) {
                self.cache_path(&mut cache, path, inode, false, MAX_FILE_PATH_CACHE_ENTRIES);
            }
        }
        Ok(())
    }

    pub(crate) fn cache_directory_path(&self, path: String, inode: u64) {
        self.cache_path(
            &mut self.directory_path_cache.borrow_mut(),
            path,
            inode,
            true,
            MAX_DIRECTORY_PATH_CACHE_ENTRIES,
        );
    }

    pub(crate) fn cache_file_path(&self, path: String, inode: u64) {
        self.cache_path(
            &mut self.file_path_cache.borrow_mut(),
            path,
            inode,
            true,
            MAX_FILE_PATH_CACHE_ENTRIES,
        );
    }

    pub(crate) fn resolve_cached_file_locator(&self, path: &str) -> Option<(u64, Vec<u8>, bool)> {
        let (inode, requires_binding_validation) = self
            .file_path_cache
            .borrow()
            .get(path)
            .map(|locator| (locator.inode, !locator.verified))?;
        let bytes = self.read_inode(inode).and_then(|bytes| {
            Self::validate_inode_magic(&bytes)?;
            if Self::inode_is_dir(&bytes) {
                return Err(invalid_fs_data(format!(
                    "cached XFS file locator for '{path}' references a directory"
                )));
            }
            Ok(bytes)
        });
        if let Ok(bytes) = bytes {
            return Some((inode, bytes, requires_binding_validation));
        }
        self.discard_cached_file_locator(path);
        None
    }

    pub(crate) fn mark_cached_file_locator_verified(&self, path: &str) {
        if let Some(locator) = self.file_path_cache.borrow_mut().get_mut(path) {
            locator.verified = true;
        }
    }

    pub(crate) fn discard_cached_file_locator(&self, path: &str) {
        self.file_path_cache.borrow_mut().remove(path);
    }

    fn cache_path(
        &self,
        cache: &mut HashMap<String, CachedLocator>,
        path: String,
        inode: u64,
        verified: bool,
        limit: usize,
    ) {
        if inode == 0 {
            return;
        }
        if let Some(existing) = cache.get_mut(&path) {
            existing.inode = inode;
            existing.verified = verified;
            return;
        }
        if cache.len() < limit {
            // Capacity includes the exported path/locator while publishing hints.
            let bytes =
                2 * path.capacity() + 3 * (std::mem::size_of::<(String, CachedLocator)>() + 1) + 64;
            if let Ok(hold) =
                self.reserve_catalog_memory(crate::XfsMemoryPurpose::LocatorCache, bytes)
            {
                cache.insert(
                    path,
                    CachedLocator {
                        inode,
                        verified,
                        _hold: hold,
                    },
                );
            }
        }
    }
}

fn export_locators(
    cache: &HashMap<String, CachedLocator>,
    omit_root: bool,
) -> Vec<(String, String)> {
    let mut locators = cache
        .iter()
        .filter(|(path, _)| !omit_root || !path.is_empty())
        .map(|(path, locator)| (path.clone(), locator.inode.to_string()))
        .collect::<Vec<_>>();
    locators.sort_by(|left, right| left.0.cmp(&right.0));
    locators
}

fn parse_locators<'a>(
    locators: impl IntoIterator<Item = (&'a String, &'a String)>,
    limit: usize,
    kind: &str,
) -> io::Result<Vec<(String, u64)>> {
    let mut parsed = Vec::new();
    for (path, locator) in locators.into_iter().take(limit) {
        let components = unix_path_components(path);
        if components.is_empty()
            || components
                .iter()
                .any(|component| matches!(*component, "." | "..") || component.contains('\0'))
        {
            return Err(invalid_fs_data(format!(
                "persisted XFS {kind} locator has an invalid path"
            )));
        }
        let inode = locator.parse::<u64>().map_err(|_| {
            invalid_fs_data(format!("persisted XFS {kind} locator has an invalid inode"))
        })?;
        if inode == 0 {
            return Err(invalid_fs_data(format!(
                "persisted XFS {kind} locator references inode 0"
            )));
        }
        parsed.push((components.join("/"), inode));
    }
    Ok(parsed)
}
