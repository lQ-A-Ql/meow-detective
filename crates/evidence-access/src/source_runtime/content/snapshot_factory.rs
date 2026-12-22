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
    hold_read_window: bool,
}

impl SnapshotFactory {
    pub fn wrap(inner: SharedReaderFactory, identity: Arc<SourceContent>) -> SharedReaderFactory {
        Arc::new(Self {
            inner,
            identity,
            hold_read_window: false,
        })
    }

    pub(crate) fn for_lvm(
        inner: SharedReaderFactory,
        identity: Arc<SourceContent>,
    ) -> SharedReaderFactory {
        Arc::new(Self {
            inner,
            identity,
            hold_read_window: true,
        })
    }

    fn wrap_reader(&self, reader: Box<dyn EvidenceReader>) -> io::Result<Box<dyn EvidenceReader>> {
        Ok(Box::new(SnapshotReader::open(
            reader,
            self.identity.clone(),
            self.hold_read_window,
        )?))
    }
}

impl EvidenceReaderFactory for SnapshotFactory {
    fn open_reader(&self) -> io::Result<Box<dyn EvidenceReader>> {
        self.validate_snapshot()?;
        self.wrap_reader(self.inner.open_reader()?)
    }
    fn open_reader_with_cancel(&self, cancel: &AtomicBool) -> io::Result<Box<dyn EvidenceReader>> {
        self.identity
            .validate_snapshot(cancel)
            .map_err(io::Error::other)?;
        self.wrap_reader(self.inner.open_reader_with_cancel(cancel)?)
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
        self.inner.reader_memory_bound()
    }
    fn reader_scope(&self) -> Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>> {
        self.inner.reader_scope()
    }
    fn bind_reader_scope(&self, scope: Arc<dyn evidence_core::reader::ReaderAllocationScope>) {
        self.inner.bind_reader_scope(scope);
    }
}
