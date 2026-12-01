use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::Arc,
};

use evidence_core::{
    reader::{EvidenceReadMetrics, ReaderResourceHold},
    EvidenceReader, ReaderInfo,
};

use super::SourceContent;

pub(crate) struct SnapshotReader {
    source: Box<dyn EvidenceReader>,
    identity: Arc<SourceContent>,
}

impl SnapshotReader {
    pub(crate) fn new(
        source: Box<dyn EvidenceReader>,
        identity: Arc<SourceContent>,
    ) -> io::Result<Self> {
        identity.validate().map_err(io::Error::other)?;
        identity.snapshot.validate()?;
        source.validate_read_scope()?;
        if source.info().size != identity.logical_size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "source length changed",
            ));
        }
        Ok(Self { source, identity })
    }
}

impl Read for SnapshotReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.read_with_control(output, &std::sync::atomic::AtomicBool::new(false), None)
    }
}

impl Seek for SnapshotReader {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        self.validate_read_scope()?;
        self.source.seek(target)
    }
}

impl EvidenceReader for SnapshotReader {
    fn info(&self) -> &ReaderInfo {
        self.source.info()
    }
    fn validate_read_scope(&self) -> io::Result<()> {
        self.identity.snapshot.validate()?;
        self.source.validate_read_scope()
    }
    fn read_with_control(
        &mut self,
        output: &mut [u8],
        cancel: &std::sync::atomic::AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<usize> {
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
