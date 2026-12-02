use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender},
        Arc,
    },
    time::Duration,
};

use evidence_core::{reader::ReaderInfo, EvidenceReader};

pub struct ReadGate {
    inner: Box<dyn EvidenceReader>,
    started: Option<SyncSender<()>>,
    resume: Receiver<()>,
    read_bytes: Arc<AtomicU64>,
}

impl ReadGate {
    pub fn new(
        inner: Box<dyn EvidenceReader>,
        started: SyncSender<()>,
        resume: Receiver<()>,
        read_bytes: Arc<AtomicU64>,
    ) -> Self {
        Self {
            inner,
            started: Some(started),
            resume,
            read_bytes,
        }
    }
}

impl Read for ReadGate {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let length = output.len().min(128);
        let count = self.inner.read(&mut output[..length])?;
        self.read_bytes.fetch_add(count as u64, Ordering::AcqRel);
        if count > 0 {
            if let Some(started) = self.started.take() {
                started.send(()).map_err(io::Error::other)?;
                self.resume
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(io::Error::other)?;
            }
        }
        Ok(count)
    }
}

impl Seek for ReadGate {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.inner.seek(from)
    }
}

impl EvidenceReader for ReadGate {
    fn info(&self) -> &ReaderInfo {
        self.inner.info()
    }

    fn validate_read_scope(&self) -> io::Result<()> {
        self.inner.validate_read_scope()
    }
}
