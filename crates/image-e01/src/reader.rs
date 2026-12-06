use evidence_core::{EvidenceReader, ReaderInfo};
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use crate::{build_segment_path, geometry::MAX_STORED_CHUNK_BYTES};

const SEQUENTIAL_PREFETCH_CHUNKS: u64 = 3;
pub(crate) const SEQUENTIAL_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;

/// E01 reader with multi-segment support.
///
/// A shared validated section index resolves chunk addresses on demand.
pub struct E01Reader {
    pub(crate) info: ReaderInfo,
    pub(crate) total_bytes: u64,
    pub(crate) chunk_size_sectors: u32,
    pub(crate) bytes_per_sector: u32,
    pub(crate) chunk_table: Arc<crate::paged_index::PagedIndex>,
    pub(crate) segment_files: Vec<std::fs::File>,
    pub(crate) segment_metadata: Option<Vec<(u64, std::time::SystemTime)>>,
    pub(crate) cursor: u64,
    pub(crate) chunk_cache: HashMap<u64, Arc<[u8]>>,
    pub(crate) chunk_cache_order: VecDeque<u64>,
    pub(crate) chunk_cache_bytes: usize,
    pub(crate) chunk_cache_enabled: bool,
    pub(crate) last_chunk_read: Option<u64>,
    pub(crate) metrics: evidence_core::reader::EvidenceReadMetrics,
    pub(crate) decoder: flate2::Decompress,
    pub(crate) resource_metadata: Option<Arc<dyn evidence_core::reader::ReaderResourceHold>>,
    pub(crate) resource_admission: Option<Arc<dyn evidence_core::reader::ReaderAdmission>>,
    pub(crate) _resource_reader: Option<Arc<dyn evidence_core::reader::ReaderResourceHold>>,
}

impl E01Reader {
    pub fn from_open_plan(plan: &crate::E01OpenPlan) -> io::Result<Self> {
        plan.open_reader()
    }

    pub(crate) fn from_parts(
        info: ReaderInfo,
        total_bytes: u64,
        chunk_size_sectors: u32,
        bytes_per_sector: u32,
        chunk_table: crate::paged_index::PagedIndex,
        segment_files: Vec<std::fs::File>,
    ) -> Self {
        let segment_metadata = segment_files
            .iter()
            .map(|f| {
                let m = f.metadata()?;
                Ok((m.len(), m.modified()?))
            })
            .collect::<io::Result<Vec<_>>>()
            .ok();
        Self {
            info,
            total_bytes,
            chunk_size_sectors,
            bytes_per_sector,
            chunk_table: Arc::new(chunk_table),
            segment_files,
            segment_metadata,
            cursor: 0,
            chunk_cache: HashMap::new(),
            chunk_cache_order: VecDeque::new(),
            chunk_cache_bytes: 0,
            chunk_cache_enabled: true,
            last_chunk_read: None,
            metrics: Default::default(),
            decoder: flate2::Decompress::new(true),
            resource_metadata: None,
            resource_admission: None,
            _resource_reader: None,
        }
    }

    /// Clone immutable parsing state while resetting cursor and cache state.
    ///
    /// Re-open every segment instead of duplicating the handles. On Windows,
    /// `File::try_clone` duplicates the OS handle to the same file object, so
    /// the file position is shared by concurrent `seek`/`read` pairs. The
    /// block provider relies on clones for parallel reads; independent file
    /// objects are required to keep those reads from corrupting each other.
    pub fn try_clone(&self) -> io::Result<Self> {
        self.re_open(&self.info.path)
    }

    /// Open independent segment handles while reusing the parsed chunk table.
    pub fn re_open(&self, source_path: &Path) -> io::Result<Self> {
        let resource_reader = self
            .resource_admission
            .as_ref()
            .map(|a| a.acquire())
            .transpose()?;
        let expected = self.segment_metadata.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "E01 segment metadata snapshot is unavailable",
            )
        })?;
        let mut segment_files = Vec::with_capacity(expected.len());
        for (index, metadata) in expected.iter().enumerate() {
            let file = std::fs::File::open(build_segment_path(source_path, index as u32 + 1))?;
            let actual = file.metadata()?;
            if (actual.len(), actual.modified()?) != *metadata {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "E01 segment changed since opening",
                ));
            }
            segment_files.push(file);
        }
        if segment_files.is_empty()
            || build_segment_path(source_path, expected.len() as u32 + 1).try_exists()?
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "E01 segment set changed since opening",
            ));
        }
        Ok(Self {
            info: self.info.clone(),
            total_bytes: self.total_bytes,
            chunk_size_sectors: self.chunk_size_sectors,
            bytes_per_sector: self.bytes_per_sector,
            chunk_table: Arc::clone(&self.chunk_table),
            segment_files,
            segment_metadata: self.segment_metadata.clone(),
            cursor: 0,
            chunk_cache: HashMap::new(),
            chunk_cache_order: VecDeque::new(),
            chunk_cache_bytes: 0,
            chunk_cache_enabled: true,
            last_chunk_read: None,
            metrics: Default::default(),
            decoder: flate2::Decompress::new(true),
            resource_metadata: self.resource_metadata.clone(),
            resource_admission: self.resource_admission.clone(),
            _resource_reader: resource_reader,
        })
    }

    /// Disable per-reader sequential chunk caching for bounded parallel scans.
    pub fn without_chunk_cache(mut self) -> Self {
        self.configure_content_scan();
        self
    }

    /// Read from an absolute image offset without discarding the sequential
    /// chunk cache when the caller is already reading forward.
    pub fn read_exact_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
        if self.cursor != offset {
            self.seek(SeekFrom::Start(offset))?;
        }
        self.read_exact(buffer)
    }

    fn read_chunk_uncached(&mut self, idx: u64) -> io::Result<Vec<u8>> {
        let index_started = std::time::Instant::now();
        let (segment, offset, compressed, stored_size) =
            self.chunk_table.lookup(idx, &mut self.segment_files)?;
        self.metrics.index_nanos += index_started.elapsed().as_nanos() as u64;
        let chunk_size = self.chunk_size_bytes();
        let chunk_start = idx.checked_mul(chunk_size).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "E01 chunk offset overflow")
        })?;
        let expected_size = chunk_size.min(self.total_bytes.saturating_sub(chunk_start));
        let chunk_bytes = usize::try_from(expected_size).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "E01 chunk size does not fit the current platform",
            )
        })?;
        let context = ChunkReadContext {
            index: idx,
            segment,
            offset,
            stored_size,
            expected_size: chunk_bytes,
            codec: if compressed { "deflate" } else { "raw" },
        };
        if segment >= self.segment_files.len() {
            return Err(context.error(
                io::ErrorKind::InvalidData,
                format!(
                    "segment is unavailable; only {} segment(s) are open",
                    self.segment_files.len()
                ),
            ));
        }

        let file = &mut self.segment_files[segment];
        let io_started = std::time::Instant::now();
        self.metrics.metadata_checks += 1;
        validate_stored_range(file, &context)?;
        file.seek(SeekFrom::Start(offset))
            .map_err(|error| context.source_error("seek source chunk", error))?;
        if compressed {
            let raw = read_stored_bytes(file, &context, context.stored_size)?;
            self.metrics.io_nanos += io_started.elapsed().as_nanos() as u64;
            self.metrics.stored_reads += 1;
            self.metrics.stored_bytes += stored_size;
            let decode_started = std::time::Instant::now();
            let result = decode_compressed_chunk(&mut self.decoder, &raw, &context);
            self.metrics.decode_nanos += decode_started.elapsed().as_nanos() as u64;
            self.metrics.decoded_chunks += 1;
            self.metrics.decoded_bytes += expected_size;
            return result;
        }
        let result = read_uncompressed_chunk(file, &context);
        self.metrics.io_nanos += io_started.elapsed().as_nanos() as u64;
        self.metrics.stored_reads += 1;
        self.metrics.stored_bytes += stored_size;
        result
    }

    fn read_chunk_cached(&mut self, idx: u64, sequential: bool) -> io::Result<Arc<[u8]>> {
        if !self.chunk_cache_enabled {
            return self
                .read_chunk_uncached(idx)
                .map(|data| Arc::<[u8]>::from(data.into_boxed_slice()));
        }
        if let Some(data) = self.cached_chunk(idx) {
            if sequential {
                self.prefetch_chunks_after(idx);
            }
            return Ok(data);
        }
        let data = Arc::<[u8]>::from(self.read_chunk_uncached(idx)?.into_boxed_slice());
        self.insert_cached_chunk(idx, Arc::clone(&data));
        if sequential {
            self.prefetch_chunks_after(idx);
        }
        Ok(data)
    }

    fn cached_chunk(&self, idx: u64) -> Option<Arc<[u8]>> {
        self.chunk_cache.get(&idx).cloned()
    }

    fn insert_cached_chunk(&mut self, idx: u64, data: Arc<[u8]>) {
        if data.len() > SEQUENTIAL_CACHE_MAX_BYTES || self.chunk_cache.contains_key(&idx) {
            return;
        }
        self.chunk_cache_bytes = self.chunk_cache_bytes.saturating_add(data.len());
        self.chunk_cache.insert(idx, data);
        self.chunk_cache_order.push_back(idx);
        while self.chunk_cache_bytes > SEQUENTIAL_CACHE_MAX_BYTES && self.chunk_cache.len() > 1 {
            if let Some(old) = self.chunk_cache_order.pop_front() {
                let data = self
                    .chunk_cache
                    .remove(&old)
                    .expect("FIFO entry must have cached bytes");
                self.chunk_cache_bytes = self.chunk_cache_bytes.saturating_sub(data.len());
            }
        }
    }

    fn prefetch_chunks_after(&mut self, idx: u64) {
        let Some(start) = idx.checked_add(1) else {
            return;
        };
        for next in start..=idx.saturating_add(SEQUENTIAL_PREFETCH_CHUNKS) {
            if next as usize >= self.chunk_table.len() || self.cached_chunk(next).is_some() {
                continue;
            }
            match self.read_chunk_uncached(next) {
                Ok(data) => {
                    self.insert_cached_chunk(next, Arc::<[u8]>::from(data.into_boxed_slice()))
                }
                Err(error) => {
                    tracing::debug!("E01 sequential prefetch stopped at chunk {next}: {error}");
                    break;
                }
            }
        }
    }

    fn read_bytes(&mut self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        if offset >= self.total_bytes {
            return Ok(0);
        }
        let mut total = 0;
        let mut position = offset;
        let chunk_size = self.chunk_size_bytes();
        while total < buffer.len() && position < self.total_bytes {
            let chunk_idx = position / chunk_size;
            let intra = (position % chunk_size) as usize;
            let sequential = self
                .last_chunk_read
                .is_some_and(|last| chunk_idx == last || chunk_idx == last + 1);
            let data = self.read_chunk_cached(chunk_idx, sequential)?;
            let available = (data.len() - intra).min(buffer.len() - total);
            buffer[total..total + available].copy_from_slice(&data[intra..intra + available]);
            total += available;
            position += available as u64;
            self.last_chunk_read = Some(chunk_idx);
        }
        Ok(total)
    }

    pub(crate) fn chunk_size_bytes(&self) -> u64 {
        u64::from(self.chunk_size_sectors) * u64::from(self.bytes_per_sector)
    }
}

fn validate_stored_range(file: &std::fs::File, context: &ChunkReadContext) -> io::Result<()> {
    if context.stored_size == 0 || context.stored_size > MAX_STORED_CHUNK_BYTES {
        return Err(context.error(
            io::ErrorKind::InvalidData,
            "stored length is zero or exceeds the parser safety limit",
        ));
    }
    let end = context
        .offset
        .checked_add(context.stored_size)
        .ok_or_else(|| context.error(io::ErrorKind::InvalidData, "stored range overflows u64"))?;
    let segment_len = file
        .metadata()
        .map_err(|error| context.source_error("inspect source segment", error))?
        .len();
    if end > segment_len {
        return Err(context.error(
            io::ErrorKind::UnexpectedEof,
            format!("stored range ends at {end}, beyond segment length {segment_len}"),
        ));
    }
    Ok(())
}

pub(crate) struct ChunkReadContext {
    pub(crate) index: u64,
    pub(crate) segment: usize,
    pub(crate) offset: u64,
    pub(crate) stored_size: u64,
    pub(crate) expected_size: usize,
    pub(crate) codec: &'static str,
}

impl ChunkReadContext {
    fn error(&self, kind: io::ErrorKind, detail: impl std::fmt::Display) -> io::Error {
        io::Error::new(kind, format!("{}: {detail}", self.description()))
    }

    fn source_error(&self, operation: &str, error: io::Error) -> io::Error {
        self.error(error.kind(), format!("{operation} failed: {error}"))
    }

    fn description(&self) -> String {
        format!(
            "E01 chunk {} codec={} segment={} offset={} stored_length={} expected_decompressed_length={}",
            self.index,
            self.codec,
            self.segment,
            self.offset,
            self.stored_size,
            self.expected_size
        )
    }
}

pub(crate) fn decode_compressed_chunk(
    decoder: &mut flate2::Decompress,
    raw: &[u8],
    context: &ChunkReadContext,
) -> io::Result<Vec<u8>> {
    if context.stored_size == 0 {
        return Err(context.error(
            io::ErrorKind::UnexpectedEof,
            "compressed chunk has zero stored length",
        ));
    }
    decoder.reset(true);
    let mut decoded = Vec::new();
    decoded
        .try_reserve_exact(context.expected_size.saturating_add(1))
        .map_err(|error| context.error(io::ErrorKind::OutOfMemory, error))?;
    let status = decoder
        .decompress_vec(raw, &mut decoded, flate2::FlushDecompress::Finish)
        .map_err(|error| {
            context.error(
                io::ErrorKind::InvalidData,
                format!("deflate decode failed: {error}"),
            )
        })?;
    if status != flate2::Status::StreamEnd
        || decoded.len() != context.expected_size
        || decoder.total_in() != raw.len() as u64
    {
        return Err(context.error(
            io::ErrorKind::InvalidData,
            format!("deflate output length was {}", decoded.len()),
        ));
    }
    Ok(decoded)
}

fn read_uncompressed_chunk(
    file: &mut std::fs::File,
    context: &ChunkReadContext,
) -> io::Result<Vec<u8>> {
    let data_length = context.expected_size as u64;
    let checksummed_length = data_length.checked_add(4).ok_or_else(|| {
        context.error(
            io::ErrorKind::InvalidData,
            "raw chunk checksum length overflows u64",
        )
    })?;
    if context.stored_size != data_length && context.stored_size != checksummed_length {
        return Err(context.error(
            io::ErrorKind::InvalidData,
            format!(
                "raw stored length must be {data_length} bytes without a checksum or {checksummed_length} bytes with a checksum"
            ),
        ));
    }
    let mut bytes = read_stored_bytes(file, context, context.stored_size)?;
    if context.stored_size == checksummed_length {
        let expected = u32::from_le_bytes(
            bytes[context.expected_size..]
                .try_into()
                .expect("four-byte checksum"),
        );
        let actual = crate::checksum::adler32(&bytes[..context.expected_size]);
        if actual != expected {
            return Err(context.error(
                io::ErrorKind::InvalidData,
                format!("raw chunk checksum mismatch: expected {expected:08x}, got {actual:08x}"),
            ));
        }
        bytes.truncate(context.expected_size);
    }
    Ok(bytes)
}

fn read_stored_bytes(
    file: &mut std::fs::File,
    context: &ChunkReadContext,
    length: u64,
) -> io::Result<Vec<u8>> {
    let length = usize::try_from(length).map_err(|_| {
        context.error(
            io::ErrorKind::InvalidData,
            "stored length does not fit the current platform",
        )
    })?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length)
        .map_err(|error| context.error(io::ErrorKind::OutOfMemory, error))?;
    bytes.resize(length, 0);
    file.read_exact(&mut bytes)
        .map_err(|error| context.source_error("read source chunk", error))?;
    Ok(bytes)
}

impl Read for E01Reader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.read_bytes(buffer, self.cursor)?;
        self.cursor += read as u64;
        Ok(read)
    }
}

impl Seek for E01Reader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.cursor = match position {
            SeekFrom::Start(position) => position.min(self.total_bytes),
            SeekFrom::End(delta) => ((self.total_bytes as i64) + delta).max(0) as u64,
            SeekFrom::Current(delta) => ((self.cursor as i64) + delta).max(0) as u64,
        }
        .min(self.total_bytes);
        self.last_chunk_read = None;
        Ok(self.cursor)
    }
}

impl EvidenceReader for E01Reader {
    fn read_metrics(&self) -> evidence_core::reader::EvidenceReadMetrics {
        self.metrics
    }
    fn configure_content_scan(&mut self) {
        self.chunk_cache_enabled = false;
        self.chunk_cache.clear();
        self.chunk_cache_order.clear();
        self.chunk_cache_bytes = 0;
    }
    fn reserve_work(
        &self,
        bytes: u64,
    ) -> io::Result<Option<Arc<dyn evidence_core::reader::ReaderResourceHold>>> {
        self.resource_admission
            .as_ref()
            .map_or(Ok(None), |admission| admission.reserve_work(bytes))
    }
    fn info(&self) -> &ReaderInfo {
        &self.info
    }

    fn preferred_read_granularity(&self) -> usize {
        usize::try_from(self.chunk_size_bytes()).unwrap_or(usize::MAX)
    }
}
