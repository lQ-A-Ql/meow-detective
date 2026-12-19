use std::io::{Read, Seek, SeekFrom};

use crate::error::{Result, SparseImageError};

mod headers;
mod mapping;

use headers::{parse_chunk_header, parse_header};

pub(crate) type GrowthHold = Box<dyn Send + Sync>;
type AdmitGrowth<'a> = dyn FnMut(u64, u64) -> std::io::Result<Option<GrowthHold>> + 'a;

struct MetadataAdmission<'a> {
    limit: u64,
    grow: &'a mut AdmitGrowth<'a>,
}

pub const MAX_SPARSE_METADATA_BYTES: u64 = 95 * 1024 * 1024;

pub const SPARSE_MAGIC: u32 = 0xed26_ff3a;
pub const SPARSE_RAW_CHUNK: u16 = 0xcac1;
pub const SPARSE_FILL_CHUNK: u16 = 0xcac2;
pub const SPARSE_DONT_CARE_CHUNK: u16 = 0xcac3;
pub const SPARSE_CRC32_CHUNK: u16 = 0xcac4;

const SPARSE_HEADER_SIZE: u16 = 28;
const SPARSE_CHUNK_HEADER_SIZE: u16 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SparseHeader {
    pub major_version: u16,
    pub minor_version: u16,
    pub file_header_size: u16,
    pub chunk_header_size: u16,
    pub block_size: u32,
    pub total_blocks: u32,
    pub total_chunks: u32,
    pub image_checksum: u32,
}

impl SparseHeader {
    pub fn logical_size(self) -> Result<u64> {
        u64::from(self.block_size)
            .checked_mul(u64::from(self.total_blocks))
            .ok_or(SparseImageError::ArithmeticOverflow("logical image size"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SparseChunkKind {
    Raw,
    Fill([u8; 4]),
    DontCare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SparseChunk {
    pub kind: SparseChunkKind,
    pub logical_offset: u64,
    pub logical_length: u64,
    pub source_offset: u64,
    pub source_length: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SparseChecksum {
    pub logical_offset: u64,
    pub source_offset: u64,
    pub value: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SparseImage {
    header: SparseHeader,
    chunks: Vec<SparseChunk>,
    checksums: Vec<SparseChecksum>,
    source_size: u64,
    logical_size: u64,
}

impl SparseImage {
    pub fn parse<R: Read + Seek>(source: &mut R, metadata_limit: u64) -> Result<Self> {
        Self::parse_admitted(source, metadata_limit, &mut |_, _| Ok(None))
    }

    pub(crate) fn parse_admitted<'a, R: Read + Seek>(
        source: &mut R,
        limit: u64,
        grow: &'a mut AdmitGrowth<'a>,
    ) -> Result<Self> {
        let source_size = source.seek(SeekFrom::End(0))?;
        source.seek(SeekFrom::Start(0))?;
        let header = parse_header(source, source_size)?;
        let logical_size = header.logical_size()?;
        source.seek(SeekFrom::Start(u64::from(header.file_header_size)))?;
        let parsed = parse_chunks(
            source,
            source_size,
            &header,
            &mut MetadataAdmission { limit, grow },
        )?;

        if parsed.logical_blocks != u64::from(header.total_blocks) {
            return Err(SparseImageError::InvalidHeader(format!(
                "chunks describe {} blocks, header declares {}",
                parsed.logical_blocks, header.total_blocks
            )));
        }
        if parsed.chunks.is_empty() && logical_size != 0 {
            return Err(SparseImageError::InvalidHeader(
                "non-empty image has no data chunks".to_string(),
            ));
        }

        Ok(Self {
            header,
            chunks: parsed.chunks,
            checksums: parsed.checksums,
            source_size,
            logical_size,
        })
    }

    pub fn header(&self) -> SparseHeader {
        self.header
    }

    pub fn logical_size(&self) -> u64 {
        self.logical_size
    }

    pub fn source_size(&self) -> u64 {
        self.source_size
    }

    pub fn chunks(&self) -> &[SparseChunk] {
        &self.chunks
    }

    pub fn checksums(&self) -> &[SparseChecksum] {
        &self.checksums
    }

    /// Verify the optional AOSP logical image checksum and CRC32 checkpoints.
    ///
    /// The sparse container remains lazy after parsing; callers that need an
    /// integrity claim must explicitly request this bounded streaming pass.
    pub fn verify_integrity<R: Read + Seek>(&self, source: &mut R) -> Result<()> {
        let mut checksum = 0u32;
        let mut checkpoint_index = 0usize;
        for chunk in &self.chunks {
            let mut remaining = chunk.logical_length;
            let mut logical_offset = chunk.logical_offset;
            let mut buffer = [0u8; 64 * 1024];
            while remaining > 0 {
                let length = remaining.min(buffer.len() as u64) as usize;
                match chunk.kind {
                    SparseChunkKind::Raw => {
                        let source_offset = chunk
                            .source_offset
                            .checked_add(logical_offset - chunk.logical_offset)
                            .ok_or(SparseImageError::ArithmeticOverflow(
                                "integrity source offset",
                            ))?;
                        source.seek(SeekFrom::Start(source_offset))?;
                        source.read_exact(&mut buffer[..length])?;
                    }
                    SparseChunkKind::Fill(pattern) => {
                        fill_pattern(
                            &mut buffer[..length],
                            &pattern,
                            logical_offset - chunk.logical_offset,
                        );
                    }
                    SparseChunkKind::DontCare => buffer[..length].fill(0),
                }
                checksum = crc32(checksum, &buffer[..length]);
                logical_offset = logical_offset.checked_add(length as u64).ok_or(
                    SparseImageError::ArithmeticOverflow("integrity logical offset"),
                )?;
                remaining -= length as u64;
            }
            while checkpoint_index < self.checksums.len()
                && self.checksums[checkpoint_index].logical_offset
                    <= chunk.logical_offset + chunk.logical_length
            {
                let checkpoint = self.checksums[checkpoint_index];
                if checkpoint.value != checksum {
                    return Err(SparseImageError::Crc32Mismatch {
                        offset: checkpoint.logical_offset,
                        expected: checkpoint.value,
                        actual: checksum,
                    });
                }
                checkpoint_index += 1;
            }
        }
        if self.header.image_checksum != 0 && self.header.image_checksum != checksum {
            return Err(SparseImageError::ChecksumMismatch {
                expected: self.header.image_checksum,
                actual: checksum,
            });
        }
        Ok(())
    }

    pub(crate) fn chunk_for(&self, offset: u64) -> Option<&SparseChunk> {
        let index = self
            .chunks
            .partition_point(|chunk| chunk.logical_offset <= offset);
        let chunk = index
            .checked_sub(1)
            .and_then(|index| self.chunks.get(index))?;
        chunk
            .logical_offset
            .checked_add(chunk.logical_length)
            .is_some_and(|end| offset < end)
            .then_some(chunk)
    }
}

// AOSP libsparse sparse_crc32 uses standard zlib CRC-32 semantics:
// pre-condition crc_in ^ ~0U, post-condition ^ ~0U.
fn crc32(checksum: u32, bytes: &[u8]) -> u32 {
    let mut checksum = !checksum;
    for byte in bytes {
        checksum ^= u32::from(*byte);
        for _ in 0..8 {
            checksum = (checksum >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(checksum & 1));
        }
    }
    !checksum
}

fn fill_pattern(buffer: &mut [u8], pattern: &[u8; 4], offset: u64) {
    let start = (offset % 4) as usize;
    for (index, byte) in buffer.iter_mut().enumerate() {
        *byte = pattern[(start + index) % 4];
    }
}

struct ParsedChunks {
    chunks: Vec<SparseChunk>,
    checksums: Vec<SparseChecksum>,
    logical_blocks: u64,
}

fn parse_chunks<R: Read + Seek>(
    source: &mut R,
    source_size: u64,
    header: &SparseHeader,
    admission: &mut MetadataAdmission<'_>,
) -> Result<ParsedChunks> {
    let mut parsed = ParsedChunks {
        chunks: Vec::new(),
        checksums: Vec::new(),
        logical_blocks: 0,
    };
    for index in 0..header.total_chunks {
        parse_next_chunk(source, source_size, header, index, &mut parsed, admission)?;
    }
    Ok(parsed)
}

fn parse_next_chunk<R: Read + Seek>(
    source: &mut R,
    source_size: u64,
    header: &SparseHeader,
    index: u32,
    parsed: &mut ParsedChunks,
    admission: &mut MetadataAdmission<'_>,
) -> Result<()> {
    let chunk_start = source.stream_position()?;
    let (chunk_type, chunk_blocks, total_size) = parse_chunk_header(source, index)?;
    let chunk_end = chunk_start
        .checked_add(u64::from(total_size))
        .ok_or(SparseImageError::ArithmeticOverflow("chunk end"))?;
    if chunk_end > source_size {
        return Err(SparseImageError::invalid_chunk(
            index,
            "chunk extends past the source file",
        ));
    }
    let payload_offset = chunk_start
        .checked_add(u64::from(header.chunk_header_size))
        .ok_or(SparseImageError::ArithmeticOverflow("chunk payload offset"))?;
    let logical_offset = parsed
        .logical_blocks
        .checked_mul(u64::from(header.block_size))
        .ok_or(SparseImageError::ArithmeticOverflow("chunk logical offset"))?;
    let descriptor = ChunkDescriptor {
        index,
        chunk_type,
        chunk_blocks,
        total_size,
        logical_offset,
        payload_offset,
    };
    let entry = parse_chunk_entry(source, header, descriptor)?;
    parsed.push(entry, chunk_blocks, header.total_blocks, index, admission)?;
    source.seek(SeekFrom::Start(chunk_end))?;
    Ok(())
}

enum ParsedEntry {
    Data(SparseChunk),
    Checksum(SparseChecksum),
}

#[derive(Debug, Clone, Copy)]
struct ChunkDescriptor {
    index: u32,
    chunk_type: u16,
    chunk_blocks: u32,
    total_size: u32,
    logical_offset: u64,
    payload_offset: u64,
}

fn parse_chunk_entry<R: Read + Seek>(
    source: &mut R,
    header: &SparseHeader,
    descriptor: ChunkDescriptor,
) -> Result<ParsedEntry> {
    if descriptor.chunk_type == SPARSE_CRC32_CHUNK {
        return parse_checksum_chunk(source, header, descriptor);
    }
    let logical_length = chunk_payload_size(header, descriptor.chunk_blocks)?;
    let source_length = match descriptor.chunk_type {
        SPARSE_RAW_CHUNK => logical_length,
        SPARSE_FILL_CHUNK => 4,
        SPARSE_DONT_CARE_CHUNK => 0,
        other => {
            return Err(SparseImageError::invalid_chunk(
                descriptor.index,
                format!("unknown chunk type 0x{other:04x}"),
            ));
        }
    };
    ensure_total_size(
        descriptor.index,
        descriptor.total_size,
        header.chunk_header_size,
        source_length,
    )?;
    let kind = match descriptor.chunk_type {
        SPARSE_RAW_CHUNK => SparseChunkKind::Raw,
        SPARSE_FILL_CHUNK => {
            SparseChunkKind::Fill(read_fill_value(source, descriptor.payload_offset)?)
        }
        SPARSE_DONT_CARE_CHUNK => SparseChunkKind::DontCare,
        other => {
            return Err(SparseImageError::invalid_chunk(
                descriptor.index,
                format!("unknown chunk type 0x{other:04x}"),
            ));
        }
    };
    Ok(ParsedEntry::Data(SparseChunk {
        kind,
        logical_offset: descriptor.logical_offset,
        logical_length,
        source_offset: descriptor.payload_offset,
        source_length,
    }))
}

fn parse_checksum_chunk<R: Read + Seek>(
    source: &mut R,
    header: &SparseHeader,
    descriptor: ChunkDescriptor,
) -> Result<ParsedEntry> {
    match descriptor.chunk_type {
        SPARSE_CRC32_CHUNK => {
            if descriptor.chunk_blocks != 0 {
                return Err(SparseImageError::invalid_chunk(
                    descriptor.index,
                    "CRC32 chunk must declare zero blocks",
                ));
            }
            ensure_total_size(
                descriptor.index,
                descriptor.total_size,
                header.chunk_header_size,
                4,
            )?;
            Ok(ParsedEntry::Checksum(SparseChecksum {
                logical_offset: descriptor.logical_offset,
                source_offset: descriptor.payload_offset,
                value: read_u32_at(source, descriptor.payload_offset)?,
            }))
        }
        _ => Err(SparseImageError::invalid_chunk(
            descriptor.index,
            "internal checksum chunk classification mismatch",
        )),
    }
}

fn chunk_payload_size(header: &SparseHeader, blocks: u32) -> Result<u64> {
    u64::from(header.block_size)
        .checked_mul(u64::from(blocks))
        .ok_or(SparseImageError::ArithmeticOverflow("chunk payload size"))
}

fn add_logical_blocks(
    logical_blocks: &mut u64,
    chunk_blocks: u32,
    total_blocks: u32,
    index: u32,
) -> Result<()> {
    *logical_blocks = logical_blocks
        .checked_add(u64::from(chunk_blocks))
        .ok_or(SparseImageError::ArithmeticOverflow("logical block count"))?;
    if *logical_blocks > u64::from(total_blocks) {
        return Err(SparseImageError::invalid_chunk(
            index,
            "chunk blocks exceed the header total",
        ));
    }
    Ok(())
}

fn ensure_total_size(
    index: u32,
    total_size: u32,
    header_size: u16,
    payload_size: u64,
) -> Result<()> {
    let expected = u64::from(header_size)
        .checked_add(payload_size)
        .ok_or(SparseImageError::ArithmeticOverflow("chunk total size"))?;
    if u64::from(total_size) != expected {
        return Err(SparseImageError::invalid_chunk(
            index,
            format!("total size {total_size} does not match expected {expected}"),
        ));
    }
    Ok(())
}

fn read_fill_value<R: Read + Seek>(source: &mut R, offset: u64) -> Result<[u8; 4]> {
    let mut value = [0u8; 4];
    source.seek(SeekFrom::Start(offset))?;
    source.read_exact(&mut value)?;
    Ok(value)
}

fn read_u32_at<R: Read + Seek>(source: &mut R, offset: u64) -> Result<u32> {
    let mut value = [0u8; 4];
    source.seek(SeekFrom::Start(offset))?;
    source.read_exact(&mut value)?;
    Ok(u32::from_le_bytes(value))
}
