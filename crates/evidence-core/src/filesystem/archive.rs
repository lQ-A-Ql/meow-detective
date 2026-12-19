use crate::filesystem::{
    FileRangeMode, FileSeekMode, FileSystemDiagnostic, FileSystemReadCapabilities,
    FileSystemReader, FsNode, ReadSeek,
};
use flate2::read::MultiGzDecoder;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc, Mutex};
use tar::Archive;

use super::archive_helpers::{
    archive_error, gzip_size, gzip_stream_looks_like_tar, strip_gzip_suffix, InflatedLimit,
};
use super::archive_index::{
    build_children, enforce_entry_limit, index_entry_cost, index_tar_entry, normalize_lookup_path,
    ArchiveEntryMeta, MAX_ARCHIVE_INFLATED_SIZE, MAX_ENTRY_SIZE,
};
use super::archive_readers::{
    skip_exact, BoundedFileReader, GzipSingleEntryReader, GzipTarEntryReader,
};
use super::read_control::ReadControl;
type TarAdmission<'a> = dyn FnMut(usize) -> io::Result<Option<Box<dyn Send + Sync>>> + 'a;
mod entry_read;

const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveKind {
    Tar,
    GzipTar,
    GzipSingle,
}

/// A read-only logical view over tar and gzip evidence without unpacking it.
pub struct ArchiveFsReader {
    source_path: PathBuf,
    data_source_name: String,
    kind: ArchiveKind,
    entries: BTreeMap<String, ArchiveEntryMeta>,
    children: BTreeMap<String, Vec<String>>,
    diagnostics: Mutex<Vec<FileSystemDiagnostic>>,
    control: ReadControl,
}

impl ArchiveFsReader {
    pub fn open(path: &Path, data_source_name: &str) -> io::Result<Self> {
        Self::open_controlled(
            path,
            data_source_name,
            ReadControl::default(),
            &mut |_| Ok(()),
            None,
        )
    }

    pub fn open_with_control(
        path: &Path,
        data_source_name: &str,
        cancel: Arc<AtomicBool>,
        deadline_unix_ms: Option<u64>,
    ) -> io::Result<Self> {
        Self::open_controlled(
            path,
            data_source_name,
            ReadControl::new(cancel, deadline_unix_ms),
            &mut |_| Ok(()),
            None,
        )
    }

    /// Charge the retained index before growing it. The caller keeps its
    /// reservation for as long as the catalog reader can use the index.
    pub fn open_for_catalog(
        path: &Path,
        data_source_name: &str,
        cancel: Arc<AtomicBool>,
        deadline_unix_ms: Option<u64>,
        reserve: &mut dyn FnMut(usize) -> io::Result<()>,
        tar_scratch: &mut TarAdmission<'_>,
    ) -> io::Result<Self> {
        Self::open_controlled(
            path,
            data_source_name,
            ReadControl::new(cancel, deadline_unix_ms),
            reserve,
            Some(tar_scratch),
        )
    }

    fn open_controlled(
        path: &Path,
        data_source_name: &str,
        control: ReadControl,
        reserve: &mut dyn FnMut(usize) -> io::Result<()>,
        tar_scratch: Option<&mut TarAdmission<'_>>,
    ) -> io::Result<Self> {
        control.check()?;
        let metadata = std::fs::metadata(path)?;
        if !metadata.is_file() {
            return Err(invalid_data("archive source is not a regular file"));
        }
        let mut magic_file = File::open(path)?;
        let mut magic = [0u8; 2];
        let is_gzip = magic_file.read_exact(&mut magic).is_ok() && magic == GZIP_MAGIC;
        control.check()?;
        if is_gzip {
            Self::open_gzip(path, data_source_name, control, reserve, tar_scratch)
        } else {
            Self::open_tar(path, data_source_name, control, reserve, tar_scratch)
        }
    }

    pub fn open_cached(path: &Path, data_source_name: &str) -> io::Result<Arc<Self>> {
        super::archive_cache::open_cached(path, data_source_name)
    }

    fn open_tar(
        path: &Path,
        data_source_name: &str,
        control: ReadControl,
        reserve: &mut dyn FnMut(usize) -> io::Result<()>,
        tar_scratch: Option<&mut TarAdmission<'_>>,
    ) -> io::Result<Self> {
        let file = File::open(path)?;
        let length = file.metadata()?.len();
        Self::index_tar(
            path,
            data_source_name,
            ArchiveKind::Tar,
            BoundedFileReader::new(file, length, control.clone()),
            control,
            reserve,
            tar_scratch,
        )
    }

    fn open_gzip(
        path: &Path,
        data_source_name: &str,
        control: ReadControl,
        reserve: &mut dyn FnMut(usize) -> io::Result<()>,
        tar_scratch: Option<&mut TarAdmission<'_>>,
    ) -> io::Result<Self> {
        if gzip_stream_looks_like_tar(path, &control)? {
            let file = File::open(path)?;
            let length = file.metadata()?.len();
            let reader = InflatedLimit::new(
                MultiGzDecoder::new(BoundedFileReader::new(file, length, control.clone())),
                MAX_ARCHIVE_INFLATED_SIZE,
                control.clone(),
            );
            Self::index_tar(
                path,
                data_source_name,
                ArchiveKind::GzipTar,
                reader,
                control,
                reserve,
                tar_scratch,
            )
        } else {
            let file_name = path
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_else(|| "payload".to_string());
            let name = strip_gzip_suffix(&file_name);
            let size = gzip_size(path, &control)?;
            if size > MAX_ENTRY_SIZE {
                return Err(invalid_data(
                    "gzip payload exceeds the per-entry size limit",
                ));
            }
            reserve(index_entry_cost(name.len(), name.len()))?;
            let mut entries = BTreeMap::new();
            entries.insert(
                name.clone(),
                ArchiveEntryMeta {
                    path: name.clone(),
                    name,
                    is_dir: false,
                    readable: true,
                    size,
                    data_offset: 0,
                    modified_at: None,
                    unix_mode: None,
                },
            );
            Self::from_index(
                path,
                data_source_name,
                ArchiveKind::GzipSingle,
                entries,
                0,
                control,
                reserve,
            )
        }
    }

    fn index_tar(
        path: &Path,
        data_source_name: &str,
        kind: ArchiveKind,
        reader: impl Read,
        control: ReadControl,
        reserve: &mut dyn FnMut(usize) -> io::Result<()>,
        tar_scratch: Option<&mut TarAdmission<'_>>,
    ) -> io::Result<Self> {
        let mut archive = Archive::new(reader);
        let mut entries = BTreeMap::new();
        let mut skipped = 0usize;
        let context = if kind == ArchiveKind::GzipTar {
            "invalid gzip tar entry"
        } else {
            "invalid tar entry"
        };
        let metered = tar_scratch.is_some();
        let mut tar_scratch = tar_scratch;
        let mut admit = |bytes| match tar_scratch.as_deref_mut() {
            Some(reserve) => reserve(bytes),
            None => Ok(None),
        };
        let items = if metered {
            archive.entries_with_reservation(&mut admit)?
        } else {
            archive.entries()?
        };
        for item in items {
            control.check()?;
            let entry = item.map_err(|error| archive_error(error, context))?;
            if index_tar_entry(&entry, &mut entries, reserve)? {
                skipped = skipped.saturating_add(1);
            }
            enforce_entry_limit(entries.len(), skipped)?;
        }
        Self::from_index(
            path,
            data_source_name,
            kind,
            entries,
            skipped,
            control,
            reserve,
        )
    }

    fn from_index(
        source_path: &Path,
        data_source_name: &str,
        kind: ArchiveKind,
        mut entries: BTreeMap<String, ArchiveEntryMeta>,
        skipped: usize,
        control: ReadControl,
        reserve: &mut dyn FnMut(usize) -> io::Result<()>,
    ) -> io::Result<Self> {
        control.check()?;
        let root_name = source_path
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| data_source_name.to_string());
        reserve(index_entry_cost(0, root_name.len()))?;
        entries
            .entry(String::new())
            .or_insert_with(|| ArchiveEntryMeta {
                path: String::new(),
                name: root_name,
                is_dir: true,
                readable: false,
                size: 0,
                data_offset: 0,
                modified_at: None,
                unix_mode: None,
            });
        let children = build_children(&entries, &control, reserve)?;
        let diagnostics = if skipped == 0 {
            Vec::new()
        } else {
            vec![FileSystemDiagnostic::new(
                crate::filesystem::FileSystemDiagnosticKind::EntryUnavailable,
                format!("Skipped {skipped} unsupported archive entries"),
            )]
        };
        Ok(Self {
            source_path: source_path.to_path_buf(),
            data_source_name: data_source_name.to_string(),
            kind,
            entries,
            children,
            diagnostics: Mutex::new(diagnostics),
            control,
        })
    }

    fn lookup(&self, path: &str) -> io::Result<&ArchiveEntryMeta> {
        let normalized = normalize_lookup_path(path)?;
        self.entries
            .get(&normalized)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "archive path not found"))
    }

    fn node_for(&self, entry: &ArchiveEntryMeta) -> FsNode {
        FsNode {
            name: entry.name.clone(),
            path: entry.path.clone(),
            is_dir: entry.is_dir,
            size: entry.size,
            hidden: entry.name.starts_with('.'),
            system: false,
            read_only: true,
            encrypted: false,
            archive: false,
            unix_mode: entry.unix_mode,
            created_at: None,
            modified_at: entry.modified_at,
            accessed_at: None,
            changed_at: None,
        }
    }
}

impl FileSystemReader for ArchiveFsReader {
    fn read_capabilities(&self) -> FileSystemReadCapabilities {
        match self.kind {
            ArchiveKind::Tar => FileSystemReadCapabilities {
                range: FileRangeMode::BoundedRandom,
                seek: FileSeekMode::Native,
            },
            ArchiveKind::GzipTar | ArchiveKind::GzipSingle => FileSystemReadCapabilities {
                range: FileRangeMode::DecodePrefix,
                seek: FileSeekMode::DecodeReplay,
            },
        }
    }

    fn root(&self) -> io::Result<FsNode> {
        self.control.check()?;
        self.entries
            .get("")
            .map(|entry| self.node_for(entry))
            .ok_or_else(|| invalid_data("archive root is missing"))
    }

    fn list_children(&self, path: &str) -> io::Result<Vec<FsNode>> {
        self.list_catalog_children(
            path,
            &mut super::CatalogMemory::new(&mut |_| Ok(()), &mut |_| Ok(None)),
        )
    }

    fn list_catalog_children(
        &self,
        path: &str,
        memory: &mut super::CatalogMemory<'_>,
    ) -> io::Result<Vec<FsNode>> {
        self.control.check()?;
        let normalized = normalize_lookup_path(path)?;
        let parent = self.lookup(&normalized)?;
        if !parent.is_dir {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "archive path is not a directory",
            ));
        }
        let mut result = Vec::new();
        for child in self.children.get(&normalized).into_iter().flatten() {
            self.control.check()?;
            if let Some(entry) = self.entries.get(child) {
                super::push_catalog_node(&mut result, self.node_for(entry), &mut |bytes| {
                    memory.retain(bytes)
                })?;
            }
        }
        result.sort_by(|left, right| {
            right
                .is_dir
                .cmp(&left.is_dir)
                .then(left.name.to_lowercase().cmp(&right.name.to_lowercase()))
                .then(left.name.cmp(&right.name))
        });
        self.control.check()?;
        Ok(result)
    }

    fn open_file(&self, path: &str) -> io::Result<Box<dyn Read>> {
        self.control.check()?;
        let entry = self.lookup(path)?.clone();
        self.open_entry(&entry)
    }

    fn take_diagnostics(&self) -> Vec<FileSystemDiagnostic> {
        self.diagnostics
            .lock()
            .map(|mut diagnostics| std::mem::take(&mut *diagnostics))
            .unwrap_or_default()
    }

    fn read_file_range(&self, path: &str, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        self.control.check()?;
        let entry = self.lookup(path)?.clone();
        if entry.is_dir {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "archive path is a directory",
            ));
        }
        if offset >= entry.size || length == 0 {
            return Ok(Vec::new());
        }
        let requested = (entry.size - offset).min(length as u64);
        let capacity = usize::try_from(requested)
            .map_err(|_| invalid_data("requested archive range exceeds host memory limits"))?;
        let mut reader = self.open_file_seekable(path)?;
        match self.kind {
            ArchiveKind::Tar => {
                reader.seek(SeekFrom::Start(offset))?;
            }
            ArchiveKind::GzipTar | ArchiveKind::GzipSingle => {
                skip_exact(&mut reader, offset, &self.control)?;
            }
        }
        let mut bytes = Vec::with_capacity(capacity);
        let mut buffer = [0u8; 32 * 1024];
        while bytes.len() < capacity {
            let remaining = (capacity - bytes.len()).min(buffer.len());
            let length = self.control.read(&mut reader, &mut buffer[..remaining])?;
            if length == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..length]);
        }
        Ok(bytes)
    }

    fn open_file_seekable(&self, path: &str) -> io::Result<Box<dyn ReadSeek>> {
        self.control.check()?;
        let entry = self.lookup(path)?.clone();
        if entry.is_dir || !entry.readable {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "archive entry is not a readable regular file",
            ));
        }
        match self.kind {
            ArchiveKind::Tar => {
                let mut file = File::open(&self.source_path)?;
                file.seek(SeekFrom::Start(entry.data_offset))?;
                Ok(Box::new(BoundedFileReader::new(
                    file,
                    entry.size,
                    self.control.clone(),
                )))
            }
            ArchiveKind::GzipTar => Ok(Box::new(GzipTarEntryReader::new(
                &self.source_path,
                entry.data_offset,
                entry.size,
                self.control.clone(),
            )?)),
            ArchiveKind::GzipSingle => Ok(Box::new(GzipSingleEntryReader::new(
                &self.source_path,
                entry.size,
                self.control.clone(),
            )?)),
        }
    }

    fn data_source_name(&self) -> &str {
        &self.data_source_name
    }
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
