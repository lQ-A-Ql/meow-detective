use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::ByteRange;
use evidence_core::{EvidenceReader, EvidenceReaderFactory, SharedReaderFactory};

pub(crate) struct WindowFactory {
    inner: SharedReaderFactory,
    windows: Arc<[ByteRange]>,
}

impl WindowFactory {
    pub(crate) fn wrap(inner: SharedReaderFactory, windows: &[ByteRange]) -> SharedReaderFactory {
        Arc::new(Self {
            inner,
            windows: windows.into(),
        })
    }
}

impl EvidenceReaderFactory for WindowFactory {
    fn open_reader(&self) -> io::Result<Box<dyn EvidenceReader>> {
        Ok(restrict(self.inner.open_reader()?, self.windows.clone()))
    }

    fn try_open_reader_with_cancel(
        &self,
        cancel: &AtomicBool,
    ) -> io::Result<Box<dyn EvidenceReader>> {
        Ok(restrict(
            self.inner.try_open_reader_with_cancel(cancel)?,
            self.windows.clone(),
        ))
    }

    fn validate_snapshot(&self) -> io::Result<()> {
        self.inner.validate_snapshot()
    }

    fn logical_size(&self) -> u64 {
        self.inner.logical_size()
    }

    fn preferred_read_granularity(&self) -> usize {
        self.inner.preferred_read_granularity()
    }

    fn capabilities(&self) -> evidence_core::ReaderCapabilities {
        self.inner.capabilities()
    }

    fn bind_reader_scope(&self, scope: Arc<dyn evidence_core::reader::ReaderAllocationScope>) {
        self.inner.bind_reader_scope(scope);
    }

    fn reader_scope(&self) -> Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>> {
        self.inner.reader_scope()
    }

    fn reader_memory_bound(&self) -> u64 {
        self.inner.reader_memory_bound()
    }
}

pub(super) fn restrict(
    reader: Box<dyn EvidenceReader>,
    windows: Arc<[ByteRange]>,
) -> Box<dyn EvidenceReader> {
    Box::new(RestrictedReader { reader, windows })
}

struct RestrictedReader {
    reader: Box<dyn EvidenceReader>,
    windows: Arc<[ByteRange]>,
}

impl RestrictedReader {
    fn limit(&mut self, len: usize) -> io::Result<usize> {
        if len == 0 {
            return Ok(0);
        }
        let position = self.reader.stream_position()?;
        let index = self
            .windows
            .partition_point(|range| range.end() <= position);
        let range = self
            .windows
            .get(index)
            .filter(|range| range.start() <= position)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "outside authorized storage range",
                )
            })?;
        Ok((range.end() - position).min(len as u64) as usize)
    }
}

impl Read for RestrictedReader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let count = self.limit(bytes.len())?;
        self.reader.read(&mut bytes[..count])
    }
}

impl Seek for RestrictedReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.reader.seek(pos)
    }
}

impl EvidenceReader for RestrictedReader {
    fn info(&self) -> &evidence_core::ReaderInfo {
        self.reader.info()
    }

    fn validate_read_scope(&self) -> io::Result<()> {
        self.reader.validate_read_scope()
    }

    fn read_with_control(
        &mut self,
        bytes: &mut [u8],
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<usize> {
        let count = self.limit(bytes.len())?;
        self.reader
            .read_with_control(&mut bytes[..count], cancel, deadline)
    }

    fn read_metrics(&self) -> evidence_core::reader::EvidenceReadMetrics {
        self.reader.read_metrics()
    }

    fn reserve_work(
        &self,
        bytes: u64,
    ) -> io::Result<Option<Arc<dyn evidence_core::reader::ReaderResourceHold>>> {
        self.reader.reserve_work(bytes)
    }
}
