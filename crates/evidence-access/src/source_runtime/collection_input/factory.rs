use std::{
    collections::BTreeSet,
    io::{self, Read, Seek, SeekFrom},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use domain::structure::{ByteRange, ByteRangeSet};
use evidence_core::{EvidenceReader, EvidenceReaderFactory, SharedReaderFactory};
use source_kernel::source_runtime::read_scope::SourceReadScope;

pub(crate) const READ_RANGE_BYTES: u64 = 4096 * 4 * std::mem::size_of::<ByteRange>() as u64;

pub struct MappedReads {
    ranges: Mutex<BTreeSet<ByteRange>>,
    metrics: Mutex<evidence_core::reader::EvidenceReadMetrics>,
    failed: AtomicBool,
    _identity: Arc<dyn evidence_core::reader::ReaderResourceHold>,
}

impl MappedReads {
    pub fn ranges(&self, size: u64) -> io::Result<Option<ByteRangeSet>> {
        let ranges = self.ranges.lock().map_err(|_| lock_error())?;
        if ranges.is_empty() {
            return Ok(None);
        }
        ByteRangeSet::new(size, ranges.iter().copied())
            .map(Some)
            .map_err(io::Error::other)
    }

    pub fn metrics(&self) -> evidence_core::reader::EvidenceReadMetrics {
        *self.metrics.lock().expect("native input metrics lock")
    }
}

pub(crate) struct MappedFactory {
    inner: SharedReaderFactory,
    scope: SourceReadScope,
    reads: Arc<MappedReads>,
}

impl MappedFactory {
    pub(crate) fn wrap(
        inner: SharedReaderFactory,
        scope: SourceReadScope,
        identity: Arc<dyn evidence_core::reader::ReaderResourceHold>,
    ) -> (SharedReaderFactory, Arc<MappedReads>) {
        let reads = Arc::new(MappedReads {
            ranges: Mutex::default(),
            metrics: Mutex::default(),
            failed: AtomicBool::new(false),
            _identity: identity,
        });
        (
            Arc::new(Self {
                inner,
                scope,
                reads: reads.clone(),
            }),
            reads,
        )
    }

    fn wrap_reader(&self, source: Box<dyn EvidenceReader>) -> io::Result<Box<dyn EvidenceReader>> {
        self.scope.validate_full()?;
        Ok(Box::new(ReadRecorder {
            reader: self.scope.wrap(source)?,
            position: 0,
            reads: self.reads.clone(),
        }))
    }
}

impl EvidenceReaderFactory for MappedFactory {
    fn bind_reader_scope(&self, allocation: Arc<dyn evidence_core::reader::ReaderAllocationScope>) {
        self.inner.bind_reader_scope(allocation);
    }
    fn reader_scope(&self) -> Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>> {
        self.inner.reader_scope()
    }
    fn reader_memory_bound(&self) -> u64 {
        self.inner.reader_memory_bound()
    }
    fn open_reader(&self) -> io::Result<Box<dyn EvidenceReader>> {
        self.validate_snapshot()?;
        self.wrap_reader(self.inner.open_reader()?)
    }
    fn try_open_reader_with_cancel(
        &self,
        cancel: &AtomicBool,
    ) -> io::Result<Box<dyn EvidenceReader>> {
        self.validate_snapshot()?;
        self.wrap_reader(self.inner.try_open_reader_with_cancel(cancel)?)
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
    fn validate_snapshot(&self) -> io::Result<()> {
        if self.reads.failed.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "mapped native input verification failed",
            ));
        }
        self.scope.validate_full()?;
        self.inner.validate_snapshot()
    }
    fn metadata_identity(&self) -> Option<&str> {
        self.inner.metadata_identity()
    }
}

struct ReadRecorder {
    reader: Box<dyn EvidenceReader>,
    position: u64,
    reads: Arc<MappedReads>,
}

impl ReadRecorder {
    fn record(&mut self, count: usize) -> io::Result<usize> {
        if count > 0 {
            let range = ByteRange::new(self.position, count as u64).map_err(io::Error::other)?;
            let mut ranges = self.reads.ranges.lock().map_err(|_| lock_error())?;
            let merged = ByteRangeSet::new(
                self.reader.info().size,
                ranges.iter().copied().chain([range]),
            )
            .map_err(io::Error::other)?;
            if merged.ranges().len() > 4096 {
                return Err(io::Error::new(
                    io::ErrorKind::OutOfMemory,
                    "native metadata read range bound exceeded",
                ));
            }
            *ranges = merged.ranges().iter().copied().collect();
            self.position = range.end();
        }
        Ok(count)
    }

    fn finish(&self, output: &mut [u8], result: io::Result<usize>) -> io::Result<usize> {
        if let Err(error) = &result {
            if !matches!(
                error.kind(),
                io::ErrorKind::Interrupted | io::ErrorKind::TimedOut
            ) {
                self.reads.failed.store(true, Ordering::Release);
            }
            output.fill(0);
        }
        result
    }
}

impl Read for ReadRecorder {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let result = self
            .reader
            .read(output)
            .and_then(|count| self.record(count));
        self.finish(output, result)
    }
}
impl Seek for ReadRecorder {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.position = self.reader.seek(position)?;
        Ok(self.position)
    }
}
impl EvidenceReader for ReadRecorder {
    fn info(&self) -> &evidence_core::ReaderInfo {
        self.reader.info()
    }
    fn validate_read_scope(&self) -> io::Result<()> {
        self.reader.validate_read_scope()
    }
    fn read_with_control(
        &mut self,
        output: &mut [u8],
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<usize> {
        let result = self
            .reader
            .read_with_control(output, cancel, deadline)
            .and_then(|count| self.record(count));
        self.finish(output, result)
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
    fn preferred_read_granularity(&self) -> usize {
        self.reader.preferred_read_granularity()
    }
    fn configure_fresh_read(&mut self) {
        self.reader.configure_fresh_read();
    }
    fn configure_content_scan(&mut self) {
        self.reader.configure_content_scan();
    }
}
impl Drop for ReadRecorder {
    fn drop(&mut self) {
        self.reads
            .metrics
            .lock()
            .expect("native input metrics lock")
            .merge(self.reader.read_metrics());
    }
}
fn lock_error() -> io::Error {
    io::Error::other("native input reads lock poisoned")
}
