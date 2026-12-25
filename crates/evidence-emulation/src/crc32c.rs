pub(crate) fn checksum(bytes: &[u8]) -> u32 {
    ::crc32c::crc32c(bytes)
}

pub(crate) fn checksum_parts(parts: &[&[u8]]) -> u32 {
    parts
        .iter()
        .fold(0u32, |crc, bytes| ::crc32c::crc32c_append(crc, bytes))
}

#[cfg(test)]
#[path = "../tests/unit/crc32c.rs"]
mod tests;
