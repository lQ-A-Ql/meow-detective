use super::{XLOG_BASIC_BLOCK_SIZE, XLOG_HEADER_CYCLE_SIZE};

const XLOG_CRC_OFFSET: usize = 32;
const XLOG_REC_SIZE: usize = 328;
const XLOG_REC_SIZE_OTHER: usize = 324;
const XLOG_REC_EXT_SIZE: usize = 260;

pub(crate) fn xlog_checksum_matches(header: &[u8], packed_body: &[u8], expected: u32) -> bool {
    [XLOG_REC_SIZE, XLOG_REC_SIZE_OTHER]
        .into_iter()
        .filter_map(|header_size| xlog_checksum(header, packed_body, header_size))
        .any(|actual| actual == expected)
}

pub(crate) fn xlog_checksum(header: &[u8], packed_body: &[u8], header_size: usize) -> Option<u32> {
    if header_size < XLOG_CRC_OFFSET + 4 || header.len() < header_size {
        return None;
    }
    let mut crc = crc32c(u32::MAX, &header[..XLOG_CRC_OFFSET]);
    crc = crc32c(crc, &[0u8; 4]);
    crc = crc32c(crc, &header[XLOG_CRC_OFFSET + 4..header_size]);

    let extension_count = packed_body
        .len()
        .div_ceil(XLOG_HEADER_CYCLE_SIZE)
        .saturating_sub(1);
    for extension in 0..extension_count {
        let start = (extension + 1).checked_mul(XLOG_BASIC_BLOCK_SIZE)?;
        let end = start.checked_add(XLOG_REC_EXT_SIZE)?;
        crc = crc32c(crc, header.get(start..end)?);
    }
    crc = crc32c(crc, packed_body);
    Some(!crc)
}

pub(crate) fn crc32c(crc: u32, bytes: &[u8]) -> u32 {
    !::crc32c::crc32c_append(!crc, bytes)
}
