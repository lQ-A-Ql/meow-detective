use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{atomic::AtomicBool, Arc},
};

use super::{EvidenceReader, NativeReadTraceSink, ReaderInfo};

/// A bounded, zero-based view over one partition in an evidence reader.
pub struct PartitionWindowReader {
    inner: Box<dyn EvidenceReader>,
    info: ReaderInfo,
    start: u64,
    length: u64,
    position: u64,
    preferred_read_granularity: usize,
}

impl PartitionWindowReader {
    /// Builds a window and rejects any declared span outside the evidence source.
    pub fn new(
        inner: Box<dyn EvidenceReader>,
        start: u64,
        length: Option<u64>,
    ) -> io::Result<Self> {
        let source_info = inner.info();
        let available = source_info.size.checked_sub(start).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "partition offset exceeds evidence length",
            )
        })?;
        let length = length.unwrap_or(available);
        if length > available {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "partition length exceeds evidence bounds",
            ));
        }
        let info = ReaderInfo {
            path: source_info.path.clone(),
            size: length,
            kind: format!("partition-window/{}", source_info.kind),
        };
        let preferred_read_granularity = inner.preferred_read_granularity();
        Ok(Self {
            inner,
            info,
            start,
            length,
            position: 0,
            preferred_read_granularity,
        })
    }

    /// Absolute byte offset of the partition in its source.
    #[must_use]
    pub fn source_offset(&self) -> u64 {
        self.start
    }

    fn read_window(
        &mut self,
        buf: &mut [u8],
        read: impl FnOnce(&mut dyn EvidenceReader, &mut [u8]) -> io::Result<usize>,
    ) -> io::Result<usize> {
        if buf.is_empty() || self.position >= self.length {
            return Ok(0);
        }
        let remaining = self.length - self.position;
        let requested = remaining.min(buf.len() as u64) as usize;
        let absolute = self.start + self.position;
        self.inner.seek(SeekFrom::Start(absolute))?;
        let read = read(self.inner.as_mut(), &mut buf[..requested])?;
        self.position += read as u64;
        Ok(read)
    }
}

impl Read for PartitionWindowReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_window(buf, |reader, output| reader.read(output))
    }
}

impl Seek for PartitionWindowReader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let next = match position {
            SeekFrom::Start(offset) => i128::from(offset),
            SeekFrom::Current(delta) => i128::from(self.position) + i128::from(delta),
            SeekFrom::End(delta) => i128::from(self.length) + i128::from(delta),
        };
        if !(0..=i128::from(u64::MAX)).contains(&next) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid seek outside partition address space",
            ));
        }
        self.position = next as u64;
        Ok(self.position)
    }
}

impl EvidenceReader for PartitionWindowReader {
    fn bind_operation_trace(&mut self, sink: Arc<dyn NativeReadTraceSink>) -> io::Result<bool> {
        self.inner.bind_operation_trace(sink)
    }

    fn read_with_control(
        &mut self,
        output: &mut [u8],
        cancel: &AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> io::Result<usize> {
        super::check_read_control(cancel, deadline_unix_ms)?;
        self.read_window(output, |reader, output| {
            reader.read_with_control(output, cancel, deadline_unix_ms)
        })
    }

    fn validate_read_scope(&self) -> io::Result<()> {
        self.inner.validate_read_scope()
    }

    fn read_metrics(&self) -> super::EvidenceReadMetrics {
        self.inner.read_metrics()
    }
    fn configure_content_scan(&mut self) {
        self.inner.configure_content_scan();
    }
    fn configure_fresh_read(&mut self) {
        self.inner.configure_fresh_read();
    }
    fn reserve_work(
        &self,
        bytes: u64,
    ) -> io::Result<Option<std::sync::Arc<dyn super::ReaderResourceHold>>> {
        self.inner.reserve_work(bytes)
    }
    fn info(&self) -> &ReaderInfo {
        &self.info
    }

    fn preferred_read_granularity(&self) -> usize {
        self.preferred_read_granularity
    }
}
