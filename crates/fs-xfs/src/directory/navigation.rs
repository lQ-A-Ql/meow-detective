use super::{
    ResidentDirectoryEntries, XfsDirectoryEntry, XfsResolvedDirectoryEntry, XFS_DIR3_FT_DIR,
    XFS_DIR3_FT_UNKNOWN,
};
use crate::inode::XfsInodeMetadata;
use crate::reader::CachedDirectoryInode;
use crate::{XfsReader, FORMAT_BTREE, FORMAT_EXTENTS, FORMAT_LOCAL};
use evidence_core::filesystem::{
    invalid_fs_data, unix_path_components, FileSystemDiagnostic, FileSystemDiagnosticKind,
};
use std::io;
use std::sync::Arc;

const MAX_DIRECTORY_INODE_CACHE_ENTRIES: usize = 32_768;
const MAX_FILESYSTEM_DIAGNOSTICS: usize = 1_000;

pub(crate) struct XfsResolvedPath {
    pub(crate) inode_number: u64,
    pub(crate) is_dir: bool,
    pub(crate) inode: Option<Vec<u8>>,
}

impl XfsReader {
    pub(crate) fn visit_directory_entries(
        &self,
        ino: u64,
        mut visit: impl FnMut(XfsResolvedDirectoryEntry) -> io::Result<()>,
    ) -> io::Result<()> {
        let inode = self
            .directory_inode_cache
            .borrow()
            .get(&ino)
            .map(|cached| cached.inode.clone())
            .map_or_else(|| self.read_inode(ino), Ok)?;
        Self::validate_inode_magic(&inode)?;
        if !Self::inode_is_dir(&inode) {
            return Err(invalid_fs_data(format!("inode {ino} is not a directory")));
        }

        let entries = self.raw_directory_entries(ino, &inode)?;
        for entry in entries
            .iter()
            .cloned()
            .filter_map(|entry| self.annotate_directory_entry(entry))
        {
            visit(entry)?;
        }
        Ok(())
    }

    fn raw_directory_entries(
        &self,
        ino: u64,
        inode: &[u8],
    ) -> io::Result<Arc<ResidentDirectoryEntries>> {
        if let Some(entries) = self.directory_entry_cache.borrow_mut().get(ino) {
            return Ok(entries);
        }

        let diagnostic_count = self.diagnostics.borrow().len();
        let format = Self::inode_format(inode)?;
        let (entries, cacheable) = match format {
            FORMAT_LOCAL => {
                let data_fork = Self::data_fork(inode)?;
                let raw = Self::parse_shortform_dir(data_fork, self.has_ftype)?;
                (
                    self.resident_shortform(Self::shortform_entries_to_directory_entries(
                        raw,
                        self.has_ftype,
                        data_fork,
                    ))?,
                    true,
                )
            }
            FORMAT_EXTENTS => match self.read_extent_directory_entries(inode) {
                Ok(entries) => (entries, true),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::OutOfMemory
                            | io::ErrorKind::Interrupted
                            | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err(error);
                }
                Err(block_error) => {
                    if !self
                        .extent_directory_data_is_all_zero(inode)
                        .unwrap_or(false)
                    {
                        return Err(block_error);
                    }
                    let data_fork = Self::data_fork(inode)?;
                    let full_literal =
                        inode.get(Self::inode_core_size(inode)..).ok_or_else(|| {
                            invalid_fs_data(format!(
                                "directory inode {ino} buffer is shorter than its core"
                            ))
                        })?;
                    let recovered = self
                        .recover_shortform_dir_entries_raw(
                            &[data_fork, full_literal],
                            self.has_ftype,
                        )
                        .ok_or_else(|| {
                            invalid_fs_data(
                                "block dir all-zero (sf->block conversion artifact), recovery failed",
                            )
                        })?;
                    (self.resident_shortform(recovered)?, false)
                }
            },
            FORMAT_BTREE => {
                let entries = self.read_btree_directory_entries(inode)?;
                (entries, true)
            }
            other => {
                return Err(invalid_fs_data(format!(
                    "directory inode {ino} uses unsupported format {other}"
                )))
            }
        };
        let entries = Arc::new(entries);
        if cacheable && self.diagnostics.borrow().len() == diagnostic_count {
            self.directory_entry_cache
                .borrow_mut()
                .insert(ino, Arc::clone(&entries));
        }
        Ok(entries)
    }

    fn resident_shortform(
        &self,
        entries: Vec<XfsDirectoryEntry>,
    ) -> io::Result<ResidentDirectoryEntries> {
        let mut resident = ResidentDirectoryEntries::default();
        self.append_directory_entries(&mut resident, entries)?;
        Ok(resident)
    }

    fn annotate_directory_entry(
        &self,
        entry: XfsDirectoryEntry,
    ) -> Option<XfsResolvedDirectoryEntry> {
        let fallback_is_dir = dirent_is_dir(entry.ftype);
        match self.child_inode_metadata(entry.inode) {
            Ok((metadata, _)) => {
                if let Err(error) = validate_dirent_type(entry.inode, entry.ftype, metadata.is_dir)
                {
                    self.record_diagnostic(
                        FileSystemDiagnostic::new(
                            FileSystemDiagnosticKind::TypeConflict,
                            error.to_string(),
                        )
                        .with_inode(entry.inode),
                    );
                }
                Some(XfsResolvedDirectoryEntry {
                    name: entry.name,
                    inode: entry.inode,
                    is_dir: metadata.is_dir,
                    metadata: Some(metadata),
                })
            }
            Err(error) => {
                let Some(is_dir) = fallback_is_dir else {
                    self.record_diagnostic(
                                FileSystemDiagnostic::new(
                                    FileSystemDiagnosticKind::EntryUnavailable,
                                    format!(
                                        "XFS directory entry '{}' inode {} was omitted because its metadata is unreadable and its file type is unknown: {}",
                                        entry.name, entry.inode, error
                                    ),
                                )
                                .with_inode(entry.inode),
                            );
                    return None;
                };
                self.record_diagnostic(
                            FileSystemDiagnostic::new(
                                FileSystemDiagnosticKind::MetadataDegraded,
                                format!(
                                    "XFS directory entry '{}' inode {} retained with directory-entry type but without inode metadata: {}",
                                    entry.name, entry.inode, error
                                ),
                            )
                            .with_inode(entry.inode),
                        );
                Some(XfsResolvedDirectoryEntry {
                    name: entry.name,
                    inode: entry.inode,
                    is_dir,
                    metadata: None,
                })
            }
        }
    }

    pub(crate) fn record_diagnostic(&self, diagnostic: FileSystemDiagnostic) {
        let mut diagnostics = self.diagnostics.borrow_mut();
        if diagnostics.len() < MAX_FILESYSTEM_DIAGNOSTICS {
            diagnostics.push(diagnostic);
        }
    }

    fn child_inode_metadata(&self, ino: u64) -> io::Result<(XfsInodeMetadata, Vec<u8>)> {
        let inode = self.read_inode(ino).map_err(|error| {
            invalid_fs_data(format!("cannot read directory child inode {ino}: {error}"))
        })?;
        let metadata = self
            .decode_inode_metadata_with_diagnostics(ino, &inode)
            .map_err(|error| {
                invalid_fs_data(format!(
                    "cannot decode directory child inode {ino} metadata: {error}"
                ))
            })?;
        Self::validate_directory_inode_metadata(ino, &inode, &metadata)?;
        if metadata.is_dir {
            let mut cache = self.directory_inode_cache.borrow_mut();
            if cache.len() < MAX_DIRECTORY_INODE_CACHE_ENTRIES && !cache.contains_key(&ino) {
                let bytes = inode.len() + 3 * (std::mem::size_of::<(u64, Vec<u8>)>() + 1);
                if let Ok(hold) =
                    self.reserve_catalog_memory(crate::XfsMemoryPurpose::InodeCache, bytes)
                {
                    cache.insert(
                        ino,
                        CachedDirectoryInode {
                            inode: inode.clone(),
                            _hold: hold,
                        },
                    );
                }
            }
        }
        Ok((metadata, inode))
    }

    fn lookup_directory_entry(&self, ino: u64, name: &str) -> io::Result<Option<XfsResolvedPath>> {
        let inode = self
            .directory_inode_cache
            .borrow()
            .get(&ino)
            .map(|cached| cached.inode.clone())
            .map_or_else(|| self.read_inode(ino), Ok)?;
        Self::validate_inode_magic(&inode)?;
        if !Self::inode_is_dir(&inode) {
            return Err(invalid_fs_data(format!("inode {ino} is not a directory")));
        }

        let entries = self.raw_directory_entries(ino, &inode)?;
        let Some(entry) = entries.iter().find(|entry| entry.name == name) else {
            return Ok(None);
        };
        let (metadata, inode) = self.child_inode_metadata(entry.inode)?;
        validate_dirent_type(entry.inode, entry.ftype, metadata.is_dir)?;
        Ok(Some(XfsResolvedPath {
            inode_number: entry.inode,
            is_dir: metadata.is_dir,
            inode: Some(inode),
        }))
    }

    pub(crate) fn resolve_path(&self, path: &str) -> io::Result<Option<(u64, bool)>> {
        Ok(self
            .resolve_path_with_inode(path)?
            .map(|resolved| (resolved.inode_number, resolved.is_dir)))
    }

    pub(crate) fn resolve_path_with_inode(
        &self,
        path: &str,
    ) -> io::Result<Option<XfsResolvedPath>> {
        let components = unix_path_components(path);
        if components.is_empty() {
            return Ok(Some(XfsResolvedPath {
                inode_number: self.root_ino,
                is_dir: true,
                inode: None,
            }));
        }
        let normalized_path = components.join("/");
        if let Some((inode_number, inode, requires_binding_validation)) =
            self.resolve_cached_file_locator(&normalized_path)
        {
            if !requires_binding_validation
                || self.persisted_file_locator_matches_path(&components, inode_number)?
            {
                self.mark_cached_file_locator_verified(&normalized_path);
                return Ok(Some(XfsResolvedPath {
                    inode_number,
                    is_dir: false,
                    inode: Some(inode),
                }));
            }
            self.discard_cached_file_locator(&normalized_path);
        }
        if let Some(inode_number) = self
            .directory_path_cache
            .borrow()
            .get(&normalized_path)
            .map(|locator| locator.inode)
        {
            return Ok(Some(XfsResolvedPath {
                inode_number,
                is_dir: true,
                inode: None,
            }));
        }

        let (mut current_inode, mut current_path, start_index) =
            self.longest_cached_directory_prefix(&components);
        for (index, component) in components.iter().enumerate().skip(start_index) {
            let is_last = index == components.len() - 1;
            let Some(resolved) = self.lookup_directory_entry(current_inode, component)? else {
                return Ok(None);
            };
            current_path = if current_path.is_empty() {
                (*component).to_string()
            } else {
                format!("{current_path}/{component}")
            };
            if resolved.is_dir {
                self.cache_directory_path(current_path.clone(), resolved.inode_number);
            }
            if is_last {
                if !resolved.is_dir {
                    self.cache_file_path(current_path, resolved.inode_number);
                }
                return Ok(Some(resolved));
            }
            if !resolved.is_dir {
                return Ok(None);
            }
            current_inode = resolved.inode_number;
        }
        Ok(None)
    }

    fn persisted_file_locator_matches_path(
        &self,
        components: &[&str],
        expected_inode: u64,
    ) -> io::Result<bool> {
        let Some(final_name) = components.last().copied() else {
            return Ok(false);
        };
        let (mut current_inode, _, start_index) = self.longest_cached_directory_prefix(components);
        for component in components
            .iter()
            .copied()
            .take(components.len().saturating_sub(1))
            .skip(start_index)
        {
            let Some(resolved) = self.lookup_directory_entry(current_inode, component)? else {
                return Ok(false);
            };
            if !resolved.is_dir {
                return Ok(false);
            }
            current_inode = resolved.inode_number;
        }
        let Some(resolved) = self.lookup_directory_entry(current_inode, final_name)? else {
            return Ok(false);
        };
        Ok(!resolved.is_dir && resolved.inode_number == expected_inode)
    }

    fn longest_cached_directory_prefix(&self, components: &[&str]) -> (u64, String, usize) {
        let cache = self.directory_path_cache.borrow();
        let mut prefix = String::new();
        let mut longest = (self.root_ino, String::new(), 0usize);
        for (index, component) in components
            .iter()
            .enumerate()
            .take(components.len().saturating_sub(1))
        {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(component);
            if let Some(inode) = cache.get(&prefix).map(|locator| locator.inode) {
                longest = (inode, prefix.clone(), index + 1);
            }
        }
        longest
    }
}

fn validate_dirent_type(ino: u64, ftype: Option<u8>, inode_is_dir: bool) -> io::Result<()> {
    let Some(ftype) = ftype.filter(|value| *value != XFS_DIR3_FT_UNKNOWN) else {
        return Ok(());
    };
    let dirent_is_dir = ftype == XFS_DIR3_FT_DIR;
    if dirent_is_dir != inode_is_dir {
        return Err(invalid_fs_data(format!(
            "directory entry type for inode {ino} conflicts with inode mode"
        )));
    }
    Ok(())
}

fn dirent_is_dir(ftype: Option<u8>) -> Option<bool> {
    ftype
        .filter(|value| *value != XFS_DIR3_FT_UNKNOWN)
        .map(|value| value == XFS_DIR3_FT_DIR)
}
