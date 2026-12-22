use std::{
    io,
    sync::{atomic::AtomicBool, Arc},
};

use evidence_core::{
    EvidenceReader, EvidenceReaderFactory, ReaderCapabilities, SharedReaderFactory,
};

use super::{SnapshotReader, SourceContent};

pub struct SnapshotFactory {
    inner: SharedReaderFactory,
    identity: Arc<SourceContent>,
}

impl SnapshotFactory {
    pub fn wrap(inner: SharedReaderFactory, identity: Arc<SourceContent>) -> SharedReaderFactory {
        Arc::new(Self { inner, identity })
    }
}

impl EvidenceReaderFactory for SnapshotFactory {
    fn open_reader(&self) -> io::Result<Box<dyn EvidenceReader>> {
        self.try_open_reader_with_cancel(&AtomicBool::new(false))
    }
    fn try_open_reader_with_cancel(
        &self,
        cancel: &AtomicBool,
    ) -> io::Result<Box<dyn EvidenceReader>> {
        evidence_core::reader::check_read_control(cancel, None)?;
        self.validate_snapshot()?;
        let scope = self.inner.reader_scope();
        Ok(Box::new(SnapshotReader::open(
            self.identity.clone(),
            cancel,
            scope.as_deref(),
            || self.inner.try_open_reader_with_cancel(cancel),
        )?))
    }
    fn validate_snapshot(&self) -> io::Result<()> {
        self.identity.snapshot.validate()?;
        self.inner.validate_snapshot()
    }
    fn logical_size(&self) -> u64 {
        self.inner.logical_size()
    }
    fn preferred_read_granularity(&self) -> usize {
        self.inner.preferred_read_granularity()
    }
    fn capabilities(&self) -> ReaderCapabilities {
        self.inner.capabilities()
    }
    fn metadata_identity(&self) -> Option<&str> {
        self.inner.metadata_identity()
    }
    fn reader_memory_bound(&self) -> u64 {
        let bytes = self.inner.reader_memory_bound();
        #[cfg(windows)]
        let bytes = bytes.saturating_add(
            super::super::snapshot::read_window::ReadWindow::buffer_bytes(&self.identity.snapshot),
        );
        bytes
    }
    fn reader_scope(&self) -> Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>> {
        self.inner.reader_scope()
    }
    fn bind_reader_scope(&self, scope: Arc<dyn evidence_core::reader::ReaderAllocationScope>) {
        self.inner.bind_reader_scope(scope);
    }
}
