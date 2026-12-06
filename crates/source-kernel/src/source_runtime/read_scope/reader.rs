use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::Arc,
};

use evidence_core::{
    reader::{EvidenceReadMetrics, ReaderResourceHold},
    EvidenceReader, ReaderInfo,
};

use super::SourceReadScope;

pub struct ScopedEvidenceReader {
    inner: Box<dyn EvidenceReader>,
    scope: SourceReadScope,
    validation: ReadValidation,
}

enum ReadValidation {
    Cached,
    Lease,
}

impl ScopedEvidenceReader {
    pub(super) fn new(inner: Box<dyn EvidenceReader>, scope: SourceReadScope) -> Self {
        Self {
            inner,
            scope,
            validation: ReadValidation::Cached,
        }
    }

    pub(super) fn for_bounded_read(inner: Box<dyn EvidenceReader>, scope: SourceReadScope) -> Self {
        Self {
            inner,
            scope,
            validation: ReadValidation::Lease,
        }
    }

    fn validate_read(&self) -> io::Result<()> {
        match self.validation {
            ReadValidation::Cached => self.scope.validate_cached(),
            ReadValidation::Lease => self.scope.validate_lease(),
        }
    }
}

impl Read for ScopedEvidenceReader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let result = (|| {
            self.validate_read()?;
            let count = self.inner.read(bytes)?;
            self.validate_read()?;
            Ok(count)
        })();
        if result.is_err() {
            bytes.fill(0);
        }
        result
    }
}

impl Seek for ScopedEvidenceReader {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        self.validate_read()?;
        let position = self.inner.seek(target)?;
        self.validate_read()?;
        Ok(position)
    }
}

impl EvidenceReader for ScopedEvidenceReader {
    fn bind_operation_trace(
        &mut self,
        sink: Arc<dyn evidence_core::reader::NativeReadTraceSink>,
    ) -> io::Result<bool> {
        self.scope.validate_cached()?;
        self.inner.bind_operation_trace(sink)
    }
    fn read_with_control(
        &mut self,
        bytes: &mut [u8],
        cancel: &std::sync::atomic::AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> io::Result<usize> {
        let result = (|| {
            self.validate_read()?;
            let length = self
                .inner
                .read_with_control(bytes, cancel, deadline_unix_ms)?;
            self.validate_read()?;
            Ok(length)
        })();
        if result.is_err() {
            bytes.fill(0);
        }
        result
    }
    fn validate_read_scope(&self) -> io::Result<()> {
        self.scope.validate_cached()?;
        self.inner.validate_read_scope()
    }
    fn info(&self) -> &ReaderInfo {
        self.inner.info()
    }
    fn read_metrics(&self) -> EvidenceReadMetrics {
        self.inner.read_metrics()
    }
    fn configure_content_scan(&mut self) {
        self.inner.configure_content_scan();
    }
    fn configure_fresh_read(&mut self) {
        self.inner.configure_fresh_read();
    }
    fn reserve_work(&self, bytes: u64) -> io::Result<Option<Arc<dyn ReaderResourceHold>>> {
        self.scope.validate_lease()?;
        self.inner.reserve_work(bytes)
    }
    fn preferred_read_granularity(&self) -> usize {
        self.inner.preferred_read_granularity()
    }
}
