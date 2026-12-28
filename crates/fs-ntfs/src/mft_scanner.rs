use crate::attribute::{
    is_unnamed_attribute, pos_is_nonresident, resident_attr_content as resident_content,
};
use crate::file_name::FileNameNamespace;
use crate::ValidatedRecord;
use chrono::{DateTime, Utc};
use domain::timestamp::ntfs_time_to_datetime;

const FILE_ATTRIBUTE_ENCRYPTED: u32 = 0x0000_4000;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;
const FILE_ATTRIBUTE_READ_ONLY: u32 = 0x0000_0001;
const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x0000_0020;
const ATTRIBUTE_FLAG_ENCRYPTED: u16 = 0x4000;
const ATTRIBUTE_HEADER_FLAGS_OFFSET: usize = 0x0C;
const STANDARD_INFORMATION_FILE_ATTRIBUTES_OFFSET: usize = 0x20;

/// Parsed MFT FILE record metadata.
#[derive(Debug, Clone)]
pub struct MftRecord {
    pub record_number: u64,
    pub sequence_number: u16,
    pub name: String,
    pub parent_ref: u64,
    pub parent_sequence_number: u16,
    pub is_dir: bool,
    pub size: u64,
    pub created_at: Option<DateTime<Utc>>,
    pub modified_at: Option<DateTime<Utc>>,
    pub accessed_at: Option<DateTime<Utc>>,
    pub changed_at: Option<DateTime<Utc>>,
    pub hidden: bool,
    pub system: bool,
    pub read_only: bool,
    pub encrypted: bool,
    pub archive: bool,
    pub has_attribute_list: bool,
    pub deleted: bool,
    pub is_valid: bool,
}

/// NTFS FILE record parser. Extracts metadata from raw MFT record bytes.
pub struct MftRecordParser {
    bytes_per_sector: u16,
    /// Reusable buffer for fixup when record_size != 1024.
    /// For the standard 1024-byte case, a stack array is used instead.
    buf: Vec<u8>,
}

impl MftRecordParser {
    pub fn new(record_size: u32, bytes_per_sector: u16) -> Self {
        Self {
            bytes_per_sector,
            buf: vec![0u8; record_size as usize],
        }
    }

    /// Parse a single MFT FILE record into an MftRecord.
    /// Returns None for invalid records. Inactive records with a valid
    /// $FILE_NAME attribute are retained and marked as deleted.
    pub fn parse(&mut self, record: &[u8], record_number: u64) -> Option<MftRecord> {
        if record.len() < 42 || &record[0..4] != b"FILE" {
            return None;
        }

        if record.len() == 1024 {
            let mut rec = [0u8; 1024];
            rec.copy_from_slice(record);
            let rec = ValidatedRecord::new(&mut rec, self.bytes_per_sector as usize).ok()?;
            return parse_mft_record(rec.bytes(), record_number);
        }

        self.buf.clear();
        self.buf.extend_from_slice(record);
        let rec = ValidatedRecord::new(&mut self.buf, self.bytes_per_sector as usize).ok()?;
        parse_mft_record(rec.bytes(), record_number)
    }

    pub(crate) fn parse_fixed(
        &mut self,
        validated: &ValidatedRecord<'_>,
        record_number: u64,
    ) -> Option<MftRecord> {
        let record = validated.bytes();
        if record.len() < 42 || &record[0..4] != b"FILE" {
            return None;
        }
        parse_mft_record(record, record_number)
    }
}

/// Core MFT record parsing logic. Extracted from MftRecordParser to allow
/// both stack-allocated (1024-byte fast path) and heap-allocated callers.
fn parse_mft_record(rec: &[u8], record_number: u64) -> Option<MftRecord> {
    let attr_off = u16::from_le_bytes([rec[0x14], rec[0x15]]) as usize;
    let flags = u16::from_le_bytes([rec[0x16], rec[0x17]]);
    let deleted = flags & 0x01 == 0;
    let is_dir = flags & 0x02 != 0;

    let mut selected: Option<FileName<'_>> = None;
    let mut size = None;
    let mut times = RecordTimes::default();
    let mut si_flags = None;
    let mut unnamed_data_encrypted = false;
    let mut has_attribute_list = false;

    let mut pos = attr_off;
    while pos + 8 < rec.len() {
        let typ = u32::from_le_bytes(rec[pos..pos + 4].try_into().ok()?);
        if typ == crate::ATTR_TYPE_END {
            break;
        }
        let len = u32::from_le_bytes(rec[pos + 4..pos + 8].try_into().ok()?) as usize;
        if len < 0x10 || len > rec.len() - pos {
            break;
        }

        let attribute = &rec[pos..pos + len];
        match typ {
            0x10 => {
                if let Some(content) = resident_content(attribute, 0, len) {
                    if content.len() >= 0x30 {
                        times = RecordTimes::from_content(content);
                    }
                    si_flags = read_u32_at(content, STANDARD_INFORMATION_FILE_ATTRIBUTES_OFFSET);
                }
            }
            crate::ATTR_TYPE_ATTRIBUTE_LIST => has_attribute_list = true,
            0x30 => FileName::select(&mut selected, attribute),
            crate::ATTR_TYPE_DATA if is_unnamed_attribute(attribute, 0) => {
                unnamed_data_encrypted |= attribute_header_flags(attribute, 0, len)
                    .is_some_and(|flags| flags & ATTRIBUTE_FLAG_ENCRYPTED != 0);
                if let Some(length) = primary_data_size(attribute) {
                    size = Some(length);
                }
            }
            _ => {}
        }

        pos += len;
    }

    let name = selected
        .as_ref()
        .map(|item| decode_file_name(item.name))
        .unwrap_or_default();
    if !record_name_is_valid(deleted, &name, record_number) {
        return None;
    }

    let reference = selected.as_ref().map_or(5, |item| item.parent);
    let fallback = selected
        .as_ref()
        .map(|item| RecordTimes::from_content(&item.content[8..]))
        .unwrap_or_default();
    let fn_flags = selected
        .as_ref()
        .and_then(|item| read_u32_at(item.content, 0x38));
    let size = size
        .or_else(|| selected.filter(|_| !is_dir).map(|item| item.size))
        .unwrap_or_default();

    Some(MftRecord {
        record_number,
        sequence_number: u16::from_le_bytes([rec[0x10], rec[0x11]]),
        name,
        parent_ref: reference & 0x0000_FFFF_FFFF_FFFF,
        parent_sequence_number: (reference >> 48) as u16,
        is_dir,
        size,
        created_at: times.created.or(fallback.created),
        modified_at: times.modified.or(fallback.modified),
        accessed_at: times.accessed.or(fallback.accessed),
        changed_at: times.changed.or(fallback.changed),
        hidden: file_has_attribute(si_flags, fn_flags, FILE_ATTRIBUTE_HIDDEN),
        system: file_has_attribute(si_flags, fn_flags, FILE_ATTRIBUTE_SYSTEM),
        read_only: file_is_read_only(si_flags, fn_flags),
        encrypted: file_has_attribute(si_flags, fn_flags, FILE_ATTRIBUTE_ENCRYPTED)
            || unnamed_data_encrypted,
        archive: file_has_attribute(si_flags, fn_flags, FILE_ATTRIBUTE_ARCHIVE),
        has_attribute_list,
        deleted,
        is_valid: true,
    })
}

fn decode_file_name(bytes: &[u8]) -> String {
    let chars: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|word| u16::from_le_bytes(*word))
        .collect();
    String::from_utf16_lossy(&chars)
}

fn record_name_is_valid(deleted: bool, name: &str, record_number: u64) -> bool {
    !name.is_empty() || (!deleted && record_number < 24)
}

fn file_is_read_only(si_flags: Option<u32>, fn_flags: Option<u32>) -> bool {
    file_has_attribute(si_flags, fn_flags, FILE_ATTRIBUTE_READ_ONLY)
}

fn file_has_attribute(si_flags: Option<u32>, fn_flags: Option<u32>, mask: u32) -> bool {
    si_flags.is_some_and(|flags| flags & mask != 0)
        || fn_flags.is_some_and(|flags| flags & mask != 0)
}

#[derive(Default)]
struct RecordTimes {
    created: Option<DateTime<Utc>>,
    modified: Option<DateTime<Utc>>,
    changed: Option<DateTime<Utc>>,
    accessed: Option<DateTime<Utc>>,
}

impl RecordTimes {
    fn from_content(bytes: &[u8]) -> Self {
        let time = |offset| ntfs_time_to_datetime(read_ntfs_time(bytes, offset));
        Self {
            created: time(0),
            modified: time(8),
            changed: time(16),
            accessed: time(24),
        }
    }
}

struct FileName<'a> {
    content: &'a [u8],
    name: &'a [u8],
    rank: u8,
    parent: u64,
    size: u64,
}

impl<'a> FileName<'a> {
    fn select(selected: &mut Option<Self>, attribute: &'a [u8]) {
        if let Some(candidate) = Self::from_attribute(attribute) {
            if selected
                .as_ref()
                .is_none_or(|best| candidate.rank > best.rank)
            {
                *selected = Some(candidate);
            }
        }
    }

    fn from_attribute(attribute: &'a [u8]) -> Option<Self> {
        let content = resident_content(attribute, 0, attribute.len())?;
        let length = usize::from(*content.get(0x40)?) * 2;
        if length == 0 {
            return None;
        }
        Some(Self {
            name: content.get(0x42..0x42 + length)?,
            rank: FileNameNamespace::from_raw(content[0x41]).rank(),
            parent: u64::from_le_bytes(content[..8].try_into().ok()?),
            size: u64::from_le_bytes(content[0x30..0x38].try_into().ok()?),
            content,
        })
    }
}

fn primary_data_size(attribute: &[u8]) -> Option<u64> {
    if pos_is_nonresident(attribute, 0) {
        if attribute.get(0x10..0x18)? != [0; 8] {
            return None;
        }
        Some(u64::from_le_bytes(
            attribute.get(0x30..0x38)?.try_into().ok()?,
        ))
    } else {
        read_u32_at(attribute, 0x10).map(u64::from)
    }
}

fn read_u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    Some(u32::from_le_bytes(bytes.get(offset..end)?.try_into().ok()?))
}

fn attribute_header_flags(record: &[u8], attr_pos: usize, attr_len: usize) -> Option<u16> {
    let attr_end = attr_pos.checked_add(attr_len)?;
    let flags_start = attr_pos.checked_add(ATTRIBUTE_HEADER_FLAGS_OFFSET)?;
    let flags_end = flags_start.checked_add(2)?;
    if flags_end > attr_end {
        return None;
    }
    Some(u16::from_le_bytes(
        record.get(flags_start..flags_end)?.try_into().ok()?,
    ))
}

/// MFT bulk scanner. Reads MFT records sequentially in large chunks.
pub struct MftScanner {
    /// Absolute offset of the MFT in the evidence file.
    mft_abs_offset: u64,
    /// Size of each MFT record in bytes.
    record_size: u32,
    /// Total number of MFT records (from $MFT $DATA size / record_size).
    total_records: u64,
    /// Bytes per sector for fixup array.
    bytes_per_sector: u16,
}

impl MftScanner {
    pub fn new(
        volume_offset: u64,
        mft_cluster: u64,
        cluster_size: u64,
        record_size: u32,
        bytes_per_sector: u16,
        mft_data_size: u64,
    ) -> Self {
        let mft_abs_offset = volume_offset + mft_cluster.saturating_mul(cluster_size);
        let total_records = if record_size > 0 {
            mft_data_size / record_size as u64
        } else {
            0
        };
        Self {
            mft_abs_offset,
            record_size,
            total_records,
            bytes_per_sector,
        }
    }

    pub fn total_records(&self) -> u64 {
        self.total_records
    }

    pub fn record_size(&self) -> u32 {
        self.record_size
    }

    pub fn mft_abs_offset(&self) -> u64 {
        self.mft_abs_offset
    }

    /// Parse a batch of MFT records from a pre-read buffer.
    /// The buffer must contain `count * record_size` bytes starting at `start_record`.
    pub fn parse_chunk(&self, buf: &[u8], start_record: u64, count: u64) -> Vec<MftRecord> {
        let mut parser = MftRecordParser::new(self.record_size, self.bytes_per_sector);
        let mut records = Vec::with_capacity(count as usize);
        let rec_size = self.record_size as usize;

        for i in 0..count as usize {
            let offset = i * rec_size;
            if offset + rec_size > buf.len() {
                break;
            }
            let record_number = start_record + i as u64;
            if let Some(rec) = parser.parse(&buf[offset..offset + rec_size], record_number) {
                records.push(rec);
            }
        }
        records
    }
}

/// Read NTFS timestamp (100-nanosecond intervals since 1601-01-01).
fn read_ntfs_time(data: &[u8], offset: usize) -> u64 {
    if offset + 8 > data.len() {
        return 0;
    }
    u64::from_le_bytes(data[offset..offset + 8].try_into().unwrap_or([0; 8]))
}

#[cfg(test)]
#[path = "../tests/unit/mft_scanner.rs"]
mod tests;
