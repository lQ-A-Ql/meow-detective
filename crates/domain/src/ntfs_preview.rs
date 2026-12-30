//! Pure domain models for bounded NTFS MFT technical inspection previews.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForensicDataRun {
    pub header: u8,
    pub length_field_size: u8,
    pub offset_field_size: u8,
    pub cluster_count: u64,
    pub relative_lcn: Option<i64>,
    pub absolute_lcn: Option<i64>,
    pub logical_offset: u64,
    pub raw: Vec<u8>,
    pub physical_offset: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NtfsTechnicalAttribute {
    pub record_offset: u32,
    pub attribute_type: u32,
    pub name: Option<String>,
    pub instance: u16,
    pub non_resident: bool,
    pub allocated_size: Option<u64>,
    pub real_size: Option<u64>,
    pub initialized_size: Option<u64>,
    pub raw: Vec<u8>,
    pub data_runs: Vec<ForensicDataRun>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NtfsAlternateStream {
    pub name: String,
    pub size: u64,
    pub allocated_size: u64,
    pub preview: Vec<u8>,
    pub preview_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NtfsTechnicalFile {
    pub inode: u64,
    pub sequence_number: u16,
    pub flags: u16,
    pub parent_reference: Option<u64>,
    pub record_offset: u64,
    pub record_size: u32,
    pub record_raw: Vec<u8>,
    pub record_decoded: Vec<u8>,
    pub source_ranges: Vec<NtfsRecordSourceRange>,
    pub attributes: Vec<NtfsTechnicalAttribute>,
    pub alternate_streams: Vec<NtfsAlternateStream>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NtfsRecordSourceRange {
    pub record_offset: u32,
    pub source_offset: u64,
    pub length: u32,
}
