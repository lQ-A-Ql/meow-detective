/// Ceph uses the reflected CRC32C polynomial with the caller-provided
/// running remainder and no final XOR.
pub const CEPH_CRC32C_INITIAL: u32 = u32::MAX;

pub fn crc32c(initial: u32, data: &[u8]) -> u32 {
    !::crc32c::crc32c_append(!initial, data)
}

pub fn ceph_crc32c(data: &[u8]) -> u32 {
    crc32c(CEPH_CRC32C_INITIAL, data)
}
