pub const MAX_FILE_RANGE_LENGTH: u32 = 1024 * 1024;

mod content;
pub use content::{DocumentPreview, DocumentSection, DocumentTable, TextPreview};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilePreviewKind {
    Image,
    Video,
    Audio,
    Document,
    ImageMetadataOnly,
}

#[derive(Debug, Clone)]
pub struct FileHandleInfo {
    pub handle_id: String,
    pub size: u64,
    pub mime: Option<String>,
    pub preview_kind: Option<FilePreviewKind>,
}

#[derive(Debug, Clone)]
pub struct OpenedFile {
    pub info: FileHandleInfo,
    pub binding: crate::structure::SourceBinding,
}

#[derive(Debug, Clone)]
pub struct FileRangeRequest {
    pub handle_id: String,
    pub offset: u64,
    pub length: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum FileRangeError {
    #[error("handleId is required")]
    MissingHandle,
    #[error("length must be greater than zero")]
    EmptyLength,
}

impl FileRangeRequest {
    pub fn validate(&mut self) -> Result<(), FileRangeError> {
        if self.handle_id.trim().is_empty() {
            return Err(FileRangeError::MissingHandle);
        }
        if self.length == 0 {
            return Err(FileRangeError::EmptyLength);
        }
        self.length = self.length.min(MAX_FILE_RANGE_LENGTH);
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct FileRange {
    pub offset: u64,
    pub bytes_read: u32,
    pub eof: bool,
    pub raw_bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct BoundFileRange {
    pub range: FileRange,
    pub source_revision: crate::structure::SourceRevisionRef,
    pub file_id: String,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct BoundFilePreview<T> {
    pub value: T,
    pub binding: crate::structure::SourceBinding,
}

#[derive(Debug, Clone)]
pub struct ImagePreview {
    pub data: Vec<u8>,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct MediaPreview {
    pub handle_id: String,
    pub mime_type: String,
    pub size: u64,
}
