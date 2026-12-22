use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{atomic::AtomicBool, Arc},
};

use evidence_core::{
    reader::{EvidenceReadMetrics, ReaderAllocationScope, ReaderResourceHold},
    EvidenceReader, ReaderInfo,
};

use super::SourceContent;

pub(crate) struct SnapshotReader {
    source: Box<dyn EvidenceReader>,
    identity: Arc<SourceContent>,
    #[cfg(windows)]
    read_window: super::super::snapshot::read_window::ReadWindow,
}

impl SnapshotReader {
    pub(crate) fn open(
        identity: Arc<SourceContent>,
        cancel: &AtomicBool,
        _scope: Option<&dyn ReaderAllocationScope>,
        open_source: impl FnOnce() -> io::Result<Box<dyn EvidenceReader>>,
    ) -> io::Result<Self> {
        evidence_core::reader::check_read_control(cancel, None)?;
        identity.validate().map_err(io::Error::other)?;
        #[cfg(windows)]
        super::super::snapshot::read_window::ReadWindow::require_capacity(
            &identity.snapshot,
            _scope,
        )?;
        let source = open_source()?;
        if source.info().size != identity.logical_size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "source length changed",
            ));
        }
        let reader = Self {
            source,
            #[cfg(windows)]
            read_window: super::super::snapshot::read_window::ReadWindow::open(
                &identity.snapshot,
                cancel,
                _scope,
            )?,
            identity,
        };
        // ReadWindow::open already checked every member on its held handle.
        #[cfg(windows)]
        reader.source.validate_read_scope()?;
        #[cfg(not(windows))]
        reader.validate_read_scope()?;
        evidence_core::reader::check_read_control(cancel, None)?;
        Ok(reader)
    }
}

impl Read for SnapshotReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.read_with_control(output, &std::sync::atomic::AtomicBool::new(false), None)
    }
}

impl Seek for SnapshotReader {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        #[cfg(not(windows))]
        self.validate_read_scope()?;
        self.source.seek(target)
    }
}

impl EvidenceReader for SnapshotReader {
    fn info(&self) -> &ReaderInfo {
        self.source.info()
    }
    fn validate_read_scope(&self) -> io::Result<()> {
        #[cfg(windows)]
        self.read_window.validate(&self.identity.snapshot)?;
        #[cfg(not(windows))]
        self.identity.snapshot.validate()?;
        self.source.validate_read_scope()
    }
    fn read_with_control(
        &mut self,
        output: &mut [u8],
        cancel: &std::sync::atomic::AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<usize> {
        #[cfg(windows)]
        let result = self.source.read_with_control(output, cancel, deadline);
        #[cfg(not(windows))]
        let result = (|| {
            self.validate_read_scope()?;
            let count = self.source.read_with_control(output, cancel, deadline)?;
            self.validate_read_scope()?;
            Ok(count)
        })();
        if result.is_err() {
            output.fill(0);
        }
        result
    }
    fn read_metrics(&self) -> EvidenceReadMetrics {
        self.source.read_metrics()
    }
    fn configure_content_scan(&mut self) {
        self.source.configure_content_scan();
    }
    fn configure_fresh_read(&mut self) {
        self.source.configure_fresh_read();
    }
    fn preferred_read_granularity(&self) -> usize {
        self.source.preferred_read_granularity()
    }
    fn reserve_work(&self, bytes: u64) -> io::Result<Option<Arc<dyn ReaderResourceHold>>> {
        self.source.reserve_work(bytes)
    }
}
