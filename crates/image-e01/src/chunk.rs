use std::io::{self, Read};

pub(crate) struct ChunkReadContext {
    pub(crate) index: u64,
    pub(crate) segment: usize,
    pub(crate) offset: u64,
    pub(crate) stored_size: u64,
    pub(crate) expected_size: usize,
    pub(crate) codec: &'static str,
}

impl ChunkReadContext {
    pub(crate) fn error(&self, kind: io::ErrorKind, detail: impl std::fmt::Display) -> io::Error {
        io::Error::new(kind, format!("{}: {detail}", self.description()))
    }

    pub(crate) fn source_error(&self, operation: &str, error: io::Error) -> io::Error {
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
    let consumed = decoder.total_in();
    let stored = raw.len() as u64;
    if status != flate2::Status::StreamEnd || decoded.len() != context.expected_size {
        return Err(context.error(
            io::ErrorKind::InvalidData,
            format!("deflate output length was {}", decoded.len()),
        ));
    }
    if consumed != stored && consumed.div_ceil(16) * 16 != stored {
        return Err(context.error(
            io::ErrorKind::InvalidData,
            format!("deflate consumed {consumed} of {stored} bytes; trailing data exceeds chunk alignment"),
        ));
    }
    Ok(decoded)
}

pub(crate) fn read_uncompressed_chunk(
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
    let checksummed = context.stored_size == checksummed_length
        || context.stored_size == checksummed_length.div_ceil(16) * 16;
    if context.stored_size != data_length && !checksummed {
        return Err(context.error(
            io::ErrorKind::InvalidData,
            format!(
                "raw stored length must be {data_length} bytes without a checksum or {checksummed_length} bytes with a checksum and optional chunk alignment"
            ),
        ));
    }
    let mut bytes = read_stored_bytes(file, context, context.stored_size)?;
    if checksummed {
        let expected = u32::from_le_bytes(
            bytes[context.expected_size..context.expected_size + 4]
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

pub(crate) fn read_stored_bytes(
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
