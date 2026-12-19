use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::Arc,
};

use evidence_core::{
    filesystem::{CatalogMemory, ReadSeek},
    FileSystemDiagnostic, FileSystemDirectoryLocator, FileSystemFileLocator, FileSystemReadMetrics,
    FileSystemReader, FsNode,
};

use super::Device;

pub(super) struct Filesystem {
    inner: Box<dyn FileSystemReader + Send>,
    device: Arc<Device>,
}

impl Filesystem {
    pub(super) fn new(inner: Box<dyn FileSystemReader + Send>, device: Arc<Device>) -> Self {
        Self { inner, device }
    }

    fn checked<T>(&self, operation: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        self.device.snapshot.validate()?;
        let result = operation()?;
        self.device.snapshot.validate()?;
        Ok(result)
    }
}

impl FileSystemReader for Filesystem {
    fn read_capabilities(&self) -> evidence_core::FileSystemReadCapabilities {
        self.inner.read_capabilities()
    }

    fn root(&self) -> io::Result<FsNode> {
        self.checked(|| self.inner.root())
    }
    fn list_children(&self, path: &str) -> io::Result<Vec<FsNode>> {
        self.checked(|| self.inner.list_children(path))
    }
    fn list_catalog_children(
        &self,
        path: &str,
        memory: &mut CatalogMemory<'_>,
    ) -> io::Result<Vec<FsNode>> {
        self.checked(|| self.inner.list_catalog_children(path, memory))
    }
    fn open_file(&self, path: &str) -> io::Result<Box<dyn Read>> {
        let inner = self.checked(|| self.inner.open_file(path))?;
        Ok(Box::new(File {
            inner,
            device: self.device.clone(),
        }))
    }
    fn read_file_range(&self, path: &str, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        self.checked(|| self.inner.read_file_range(path, offset, length))
    }
    fn open_file_seekable(&self, path: &str) -> io::Result<Box<dyn ReadSeek>> {
        let inner = self.checked(|| self.inner.open_file_seekable(path))?;
        Ok(Box::new(File {
            inner,
            device: self.device.clone(),
        }))
    }
    fn take_diagnostics(&self) -> Vec<FileSystemDiagnostic> {
        self.inner.take_diagnostics()
    }
    fn directory_locators(&self) -> Vec<FileSystemDirectoryLocator> {
        self.inner.directory_locators()
    }
    fn file_locators(&self) -> Vec<FileSystemFileLocator> {
        self.inner.file_locators()
    }
    fn seed_directory_locators(&self, locators: &[FileSystemDirectoryLocator]) -> io::Result<()> {
        self.checked(|| self.inner.seed_directory_locators(locators))
    }
    fn seed_file_locators(&self, locators: &[FileSystemFileLocator]) -> io::Result<()> {
        self.checked(|| self.inner.seed_file_locators(locators))
    }
    fn read_metrics(&self) -> FileSystemReadMetrics {
        self.inner.read_metrics()
    }
    fn data_source_name(&self) -> &str {
        self.inner.data_source_name()
    }
}

struct File<R> {
    inner: R,
    device: Arc<Device>,
}

impl<R: Read> Read for File<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.device.snapshot.validate()?;
        let count = self.inner.read(output)?;
        if let Err(error) = self.device.snapshot.validate() {
            output[..count].fill(0);
            return Err(error);
        }
        Ok(count)
    }
}

impl<R: Seek> Seek for File<R> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.device.snapshot.validate()?;
        let position = self.inner.seek(position)?;
        self.device.snapshot.validate()?;
        Ok(position)
    }
}
