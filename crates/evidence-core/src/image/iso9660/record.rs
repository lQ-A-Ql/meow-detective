use super::{invalid_data, BLOCK_SIZE};
use std::io;

pub(super) fn directory_record_name(
    bytes: &[u8],
    position: usize,
    length: usize,
) -> io::Result<(&[u8], &[u8])> {
    if length < 34 || position + length > bytes.len() {
        return Err(invalid_data("ISO9660 directory record is truncated"));
    }
    if position % BLOCK_SIZE as usize + length > BLOCK_SIZE as usize {
        return Err(invalid_data(
            "ISO9660 directory record crosses a block boundary",
        ));
    }
    let record = &bytes[position..position + length];
    if record[1] != 0 || record[26] != 0 || record[27] != 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ISO9660 extended attributes and interleaved extents are unsupported",
        ));
    }
    if record[25] & 0x80 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ISO9660 multi-extent files are unsupported",
        ));
    }
    let name_len = record[32] as usize;
    let name = record
        .get(33..33 + name_len)
        .ok_or_else(|| invalid_data("ISO9660 directory name exceeds record"))?;
    Ok((record, name))
}
