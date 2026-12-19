use crate::reader::ExfatReader;
use evidence_core::filesystem::{
    file_not_found, fs_out_of_memory, invalid_fs_data, path_components, path_is_directory,
    CatalogMemory,
};
use std::io::{self, Read, Seek, SeekFrom};

pub(crate) struct ResolvedEntry {
    pub(crate) cluster: u32,
    pub(crate) is_dir: bool,
    pub(crate) valid_data_length: u64,
    pub(crate) data_length: u64,
    pub(crate) no_fat_chain: bool,
}

impl ExfatReader {
    pub(crate) fn resolve_path(&self, path: &str) -> io::Result<Option<ResolvedEntry>> {
        self.resolve_path_with_memory(
            path,
            &mut CatalogMemory::new(&mut |_| Ok(()), &mut |_| Ok(None)),
        )
    }

    pub(crate) fn resolve_path_with_memory(
        &self,
        path: &str,
        memory: &mut CatalogMemory<'_>,
    ) -> io::Result<Option<ResolvedEntry>> {
        let components = path_components(path);
        if components.is_empty() {
            return Ok(Some(ResolvedEntry {
                cluster: self.boot.first_cluster_of_root,
                is_dir: true,
                valid_data_length: 0,
                data_length: 0,
                no_fat_chain: false,
            }));
        }

        let mut resolved = ResolvedEntry {
            cluster: self.boot.first_cluster_of_root,
            is_dir: true,
            valid_data_length: 0,
            data_length: 0,
            no_fat_chain: false,
        };
        for component in components {
            if !resolved.is_dir {
                return Ok(None);
            }

            let mut found = None;
            self.visit_directory_entries(
                resolved.cluster,
                resolved.no_fat_chain,
                resolved.data_length,
                memory,
                |entry, _| {
                    if found.is_none() && self.names_equal(&entry.name, component) {
                        found = Some(entry);
                    }
                    Ok(())
                },
            )?;
            let Some(entry) = found else {
                return Ok(None);
            };

            resolved = ResolvedEntry {
                cluster: entry.first_cluster,
                is_dir: entry.is_directory(),
                valid_data_length: entry.valid_data_length,
                data_length: entry.data_length,
                no_fat_chain: entry.no_fat_chain,
            };
        }

        Ok(Some(resolved))
    }

    /// Read a file range by path without materializing the whole file.
    pub fn read_file_range(&self, path: &str, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        let entry = self.resolve_file(path)?;
        let count = ExfatReader::bounded_range_len(entry.data_length, offset, length)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        let initialized = ExfatReader::bounded_range_len(entry.valid_data_length, offset, count)?;
        if initialized < count {
            // Do not synthesize bytes for an allocation that the FAT does not support.
            self.require_complete_file_chain(&entry)?;
        }
        let mut bytes = self.read_entry_range(
            entry.cluster,
            entry.data_length,
            entry.no_fat_chain,
            offset,
            initialized,
        )?;
        bytes
            .try_reserve_exact(count - bytes.len())
            .map_err(|_| fs_out_of_memory("requested exFAT range is too large"))?;
        bytes.resize(count, 0);
        Ok(bytes)
    }

    fn resolve_file(&self, path: &str) -> io::Result<ResolvedEntry> {
        let entry = self
            .resolve_path(path)?
            .ok_or_else(|| file_not_found(path))?;
        if entry.is_dir {
            return Err(path_is_directory(path));
        }

        if entry.valid_data_length > entry.data_length {
            return Err(invalid_fs_data("exFAT ValidDataLength exceeds DataLength"));
        }
        self.validate_file_allocation(entry.cluster, entry.data_length, entry.no_fat_chain)?;
        Ok(entry)
    }

    // The contiguous run is already checked in resolve_file. Traversing the FAT
    // is needed at open or before zero fill, not for an initialized-only range.
    fn require_complete_file_chain(&self, entry: &ResolvedEntry) -> io::Result<()> {
        if !entry.no_fat_chain && entry.data_length != 0 {
            self.validate_chain_matches_length(entry.cluster, entry.data_length)?;
        }
        Ok(())
    }

    pub(crate) fn open_file_cursor(&self, path: &str) -> io::Result<LogicalFileCursor> {
        let entry = self.resolve_file(path)?;
        self.require_complete_file_chain(&entry)?;
        let length = usize::try_from(entry.valid_data_length).map_err(|_| {
            fs_out_of_memory("initialized exFAT file data exceeds addressable memory")
        })?;
        let data = self.read_entry_range(
            entry.cluster,
            entry.data_length,
            entry.no_fat_chain,
            0,
            length,
        )?;
        Ok(LogicalFileCursor {
            initialized: io::Cursor::new(data),
            length: entry.data_length,
        })
    }
}

/// The initialized prefix is buffered as before; the logical zero tail is never buffered.
pub(crate) struct LogicalFileCursor {
    initialized: io::Cursor<Vec<u8>>,
    length: u64,
}

impl Read for LogicalFileCursor {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let offset = self.initialized.position();
        let count = ExfatReader::bounded_range_len(self.length, offset, buffer.len())?;
        let initialized = self.initialized.read(&mut buffer[..count])?;
        buffer[initialized..count].fill(0);
        self.initialized.set_position(offset + count as u64);
        Ok(count)
    }
}

impl Seek for LogicalFileCursor {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        match position {
            SeekFrom::End(delta) => {
                let offset = self.length.checked_add_signed(delta).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "seek outside addressable range",
                    )
                })?;
                self.initialized.set_position(offset);
                Ok(offset)
            }
            position => self.initialized.seek(position),
        }
    }
}
