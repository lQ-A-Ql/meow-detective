use serde::{Deserialize, Serialize};

/// Text preview DTO
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextPreviewDto {
    /// Text content
    pub content: String,
    /// Encoding name (UTF-8, GBK, etc.)
    pub encoding: String,
    /// Whether content was truncated
    pub is_truncated: bool,
    /// Number of lines
    pub line_count: usize,
    /// Whether file is binary
    pub is_binary: bool,
    /// Programming language (for syntax highlighting)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Hex dump of first 64KB for binary files
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hex_dump: Option<String>,
}

/// Structured table payload for sheet/database-table sections, letting the
/// frontend render real tables instead of joined text lines.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentTableDto {
    /// Column headers (spreadsheet letters or database column names)
    pub columns: Vec<String>,
    /// Bounded cell-grid rows; each row aligns with `columns`
    pub rows: Vec<Vec<String>>,
}

/// A titled text section inside a document preview (page, sheet, table, …).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentSectionDto {
    /// Section title (e.g. "Page 1", "Sheet: Summary", "Table: logins")
    pub title: String,
    /// Bounded text lines of the section
    pub lines: Vec<String>,
    /// Structured cell grid for spreadsheet/database sections
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<DocumentTableDto>,
}

/// Structured preview for document-like files (PDF, Office Open XML, SQLite).
///
/// This is a bounded text extraction, not a layout renderer; binary payloads
/// and images are never inlined.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentPreviewDto {
    /// Document kind: pdf | docx | xlsx | pptx | sqlite
    pub kind: String,
    /// Short summary (e.g. "12 pages", "3 sheets, 2 tables read")
    pub summary: String,
    /// Bounded sections
    pub sections: Vec<DocumentSectionDto>,
    /// Whether content was truncated by the preview bounds
    pub truncated: bool,
    /// Non-fatal per-part warnings
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Bounded image metadata extracted from the evidence bytes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageMetadataDto {
    pub status: ImageMetadataStatusDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orientation: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub make: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub software: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_time_original: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub create_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modify_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lens_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latitude: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longitude: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altitude: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gps_date_time: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<ImageMetadataWarningDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exif_blocks: Vec<ImageExifBlockDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub structure: Option<ImageStructureDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImageMetadataStatusDto {
    Present,
    Absent,
    Unsupported,
    Corrupt,
    Oversized,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImageIssueSeverityDto {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageMetadataWarningDto {
    pub code: String,
    pub severity: ImageIssueSeverityDto,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageExifBlockDto {
    pub source: String,
    pub offset: u64,
    pub length: u64,
    pub decoded: bool,
    pub field_count: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<ImageMetadataWarningDto>,
}

/// Bounded container-level (S0) structure evidence for one image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageStructureDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declared_end: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trailing_bytes: Option<u64>,
    pub truncated: bool,
    pub segment_count: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<ImageSegmentDto>,
    pub segments_truncated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<ImageStructureFindingDto>,
    pub hashes: ImageStructureHashesDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSegmentDto {
    pub kind: String,
    pub offset: u64,
    pub length: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageStructureFindingDto {
    pub code: String,
    pub severity: ImageIssueSeverityDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageStructureHashesDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub whole_file_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trailing_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trailing_hashed_bytes: Option<u64>,
}

#[cfg(test)]
#[path = "../../tests/unit/dto/viewer.rs"]
mod tests;
