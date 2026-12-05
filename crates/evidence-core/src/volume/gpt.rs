//! GPT partition metadata and bounded disk-table access.

/// GRUB's native BIOS boot partition type.
pub const BIOS_BOOT_PARTITION_GUID: [u8; 16] = *b"Hah!IdontNeedEFI";

pub fn read_gpt_partitions<R: std::io::Read + std::io::Seek + ?Sized>(
    reader: &mut R,
    disk_bytes: u64,
) -> std::io::Result<Option<Vec<GptPartition>>> {
    Ok(read_gpt_table(reader, disk_bytes)?.map(|table| table.partitions))
}

pub struct GptTable {
    pub header: GptHeader,
    pub partitions: Vec<GptPartition>,
}

pub fn read_gpt_table<R: std::io::Read + std::io::Seek + ?Sized>(
    reader: &mut R,
    disk_bytes: u64,
) -> std::io::Result<Option<GptTable>> {
    use std::io::{Error, ErrorKind, SeekFrom};
    if disk_bytes < 1024 {
        return Ok(None);
    }
    let mut bytes = [0; 512];
    reader.seek(SeekFrom::Start(512))?;
    reader.read_exact(&mut bytes)?;
    if &bytes[..8] != b"EFI PART" {
        return Ok(None);
    }
    let invalid = || Error::new(ErrorKind::InvalidData, "GPT partition geometry is invalid");
    let header = parse_gpt_header(&bytes).ok_or_else(invalid)?;
    if header.partition_count == 0
        || header.partition_count > 4096
        || !(128..=4096).contains(&header.entry_size)
        || !header.entry_size.is_multiple_of(8)
    {
        return Err(invalid());
    }
    let length = u64::from(header.partition_count)
        .checked_mul(u64::from(header.entry_size))
        .ok_or_else(invalid)?;
    let offset = header
        .partition_entry_lba
        .checked_mul(512)
        .ok_or_else(invalid)?;
    if offset < 1024
        || offset
            .checked_add(length)
            .is_none_or(|end| end > disk_bytes)
    {
        return Err(invalid());
    }
    let mut entries = vec![0; length as usize];
    reader.seek(SeekFrom::Start(offset))?;
    reader.read_exact(&mut entries)?;
    let partitions = parse_gpt_entries(&entries, header.entry_size, header.partition_count);
    if partitions.iter().any(|partition| {
        partition.start_lba > partition.end_lba
            || partition
                .end_lba
                .checked_add(1)
                .and_then(|end| end.checked_mul(512))
                .is_none_or(|end| end > disk_bytes)
    }) {
        return Err(invalid());
    }
    Ok(Some(GptTable { header, partitions }))
}

#[derive(Debug, Clone)]
pub struct GptHeader {
    /// Disk GUID stored in the GPT header, distinct from every partition GUID.
    pub disk_guid: [u8; 16],
    pub first_usable_lba: u64,
    pub last_usable_lba: u64,
    pub partition_entry_lba: u64,
    pub partition_count: u32,
    pub entry_size: u32,
}

/// GPT Partition Entry (128 bytes): type GUID, unique GUID, start/end LBA, name.
#[derive(Debug, Clone)]
pub struct GptPartition {
    pub index: usize,
    pub type_guid: [u8; 16],
    pub unique_guid: [u8; 16],
    pub start_lba: u64,
    pub end_lba: u64,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GptPartitionType {
    EfiSystem,
    MicrosoftReserved,
    MicrosoftBasicData,
    WindowsRecovery,
    LinuxLvm,
    AppleHfs,
    AppleApfs,
    Unknown,
}

/// Read GPT header from sector 1 (offset 512)
pub fn parse_gpt_header(data: &[u8]) -> Option<GptHeader> {
    if data.len() < 92 {
        return None;
    }
    if &data[0..8] != b"EFI PART" {
        return None;
    }
    let header_size = u32::from_le_bytes(data[12..16].try_into().ok()?);
    if header_size < 92 || header_size as usize > data.len() {
        return None;
    }
    Some(GptHeader {
        disk_guid: data[56..72].try_into().ok()?,
        first_usable_lba: u64::from_le_bytes(data[40..48].try_into().ok()?),
        last_usable_lba: u64::from_le_bytes(data[48..56].try_into().ok()?),
        partition_entry_lba: u64::from_le_bytes(data[72..80].try_into().ok()?),
        partition_count: u32::from_le_bytes(data[80..84].try_into().ok()?),
        entry_size: u32::from_le_bytes(data[84..88].try_into().ok()?),
    })
}

/// Read partition entries from a buffer containing all entries.
/// `data` should be entry_count * entry_size bytes.
pub fn parse_gpt_entries(data: &[u8], entry_size: u32, count: u32) -> Vec<GptPartition> {
    // Guard against malformed GPT headers: the minimum useful entry is 128 bytes
    // (enough to hold type GUID, unique GUID, start/end LBA, and name fields).
    if (entry_size as usize) < 128 {
        return Vec::new();
    }
    let mut parts = Vec::new();
    for (i, entry) in data
        .chunks_exact(entry_size as usize)
        .take(count as usize)
        .enumerate()
    {
        let mut type_guid = [0u8; 16];
        type_guid.copy_from_slice(&entry[0..16]);
        let mut unique_guid = [0u8; 16];
        unique_guid.copy_from_slice(&entry[16..32]);
        let start = u64::from_le_bytes(entry[32..40].try_into().unwrap_or([0; 8]));
        let end = u64::from_le_bytes(entry[40..48].try_into().unwrap_or([0; 8]));
        if (start == 0 && end == 0) || end < start {
            continue;
        }
        // Safe name extraction — ensure we don't read past entry boundary
        let name_end = 128.min(entry.len());
        let name_raw = if name_end > 56 {
            &entry[56..name_end]
        } else {
            &[]
        };
        let chars: Vec<u16> = name_raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect();
        let name = String::from_utf16_lossy(&chars);
        parts.push(GptPartition {
            index: i + 1,
            type_guid,
            unique_guid,
            start_lba: start,
            end_lba: end,
            name,
        });
    }
    parts
}

/// Known partition type GUIDs
const MS_BASIC_DATA: [u8; 16] = [
    0xA2, 0xA0, 0xD0, 0xEB, 0xE5, 0xB9, 0x33, 0x44, 0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7,
];
const EFI_SYSTEM: [u8; 16] = [
    0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B,
];
const MS_RESERVED: [u8; 16] = [
    0x16, 0xE3, 0xC9, 0xE3, 0x5C, 0x0B, 0xB8, 0x4D, 0x81, 0x7D, 0xF9, 0x2D, 0xF0, 0x02, 0x15, 0xAE,
];
const WINDOWS_RECOVERY: [u8; 16] = [
    0xA4, 0xBB, 0x94, 0xDE, 0xD1, 0x06, 0x40, 0x4D, 0xA1, 0x6A, 0xBF, 0xD5, 0x01, 0x79, 0xD6, 0xAC,
];
const LINUX_LVM: [u8; 16] = [
    0x79, 0xD3, 0xD6, 0xE6, 0x07, 0xF5, 0xC2, 0x44, 0xA2, 0x3C, 0x23, 0x8F, 0x2A, 0x3D, 0xF9, 0x28,
];
const APPLE_HFS: [u8; 16] = [
    0x00, 0x53, 0x46, 0x48, 0x00, 0x00, 0xAA, 0x11, 0xAA, 0x11, 0x00, 0x30, 0x65, 0x43, 0xEC, 0xAC,
];
const APPLE_APFS: [u8; 16] = [
    0xEF, 0x57, 0x34, 0x7C, 0x00, 0x00, 0xAA, 0x11, 0xAA, 0x11, 0x00, 0x30, 0x65, 0x43, 0xEC, 0xAC,
];

pub fn classify_partition_type(type_guid: &[u8; 16]) -> GptPartitionType {
    match *type_guid {
        EFI_SYSTEM => GptPartitionType::EfiSystem,
        MS_RESERVED => GptPartitionType::MicrosoftReserved,
        MS_BASIC_DATA => GptPartitionType::MicrosoftBasicData,
        WINDOWS_RECOVERY => GptPartitionType::WindowsRecovery,
        LINUX_LVM => GptPartitionType::LinuxLvm,
        APPLE_HFS => GptPartitionType::AppleHfs,
        APPLE_APFS => GptPartitionType::AppleApfs,
        _ => GptPartitionType::Unknown,
    }
}

pub fn partition_type_name(partition_type: GptPartitionType) -> &'static str {
    match partition_type {
        GptPartitionType::EfiSystem => "EFI system",
        GptPartitionType::MicrosoftReserved => "Microsoft reserved",
        GptPartitionType::MicrosoftBasicData => "Microsoft basic data",
        GptPartitionType::WindowsRecovery => "Windows recovery",
        GptPartitionType::LinuxLvm => "Linux LVM",
        GptPartitionType::AppleHfs => "Apple HFS/HFS+",
        GptPartitionType::AppleApfs => "Apple APFS",
        GptPartitionType::Unknown => "Unknown",
    }
}

pub fn format_guid(type_guid: &[u8; 16]) -> String {
    let d1 = u32::from_le_bytes([type_guid[0], type_guid[1], type_guid[2], type_guid[3]]);
    let d2 = u16::from_le_bytes([type_guid[4], type_guid[5]]);
    let d3 = u16::from_le_bytes([type_guid[6], type_guid[7]]);
    format!(
        "{d1:08X}-{d2:04X}-{d3:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        type_guid[8],
        type_guid[9],
        type_guid[10],
        type_guid[11],
        type_guid[12],
        type_guid[13],
        type_guid[14],
        type_guid[15]
    )
}

/// Find first partition that looks like a Windows data partition (NTFS/FAT)
pub fn find_first_data_partition(parts: &[GptPartition]) -> Option<&GptPartition> {
    parts
        .iter()
        .find(|p| p.type_guid == MS_BASIC_DATA && p.start_lba > 0)
}

#[cfg(test)]
#[path = "../../tests/unit/volume/gpt.rs"]
mod tests;
