//! Structured preview for document-like evidence files: PDF, Office Open XML
//! (docx/xlsx/pptx), and SQLite databases. Output is a bounded text
//! extraction, never a layout render or inlined binary payload.

use domain::evidence_io::FilePreviewKind;
use domain::evidence_io::{DocumentPreview, DocumentSection};

use super::office_preview::{office_docx_lines, preview_office_part, preview_pptx, preview_xlsx};
use super::{
    open_file_handle_real, preview_bytes::read_inline_preview_bytes_for_file, PreviewReadContext,
};
use crate::file_service::FileServiceError;

const MAX_DOCUMENT_PREVIEW_BYTES: u64 = 64 * 1024 * 1024;
const MAX_PDF_PAGES: usize = 10;
pub(crate) const MAX_SECTION_LINES: usize = 200;
pub(crate) const MAX_LINE_CHARS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DocumentKind {
    Pdf,
    Docx,
    Xlsx,
    Pptx,
    Sqlite,
}

impl DocumentKind {
    fn from_mime(mime: &str) -> Option<Self> {
        match mime {
            "application/pdf" => Some(Self::Pdf),
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => {
                Some(Self::Docx)
            }
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some(Self::Xlsx),
            "application/vnd.openxmlformats-officedocument.presentationml.presentation" => {
                Some(Self::Pptx)
            }
            "application/x-sqlite3" => Some(Self::Sqlite),
            _ => None,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Docx => "docx",
            Self::Xlsx => "xlsx",
            Self::Pptx => "pptx",
            Self::Sqlite => "sqlite",
        }
    }
}

/// Build a structured document preview for a file entry.
pub fn document_preview_for_file<C>(
    mut context: C,
    file_id: &str,
) -> Result<DocumentPreview, FileServiceError>
where
    C: PreviewReadContext,
{
    let handle = open_file_handle_real(&mut context, file_id)?;
    if handle.preview_kind != Some(FilePreviewKind::Document) {
        return Err(FileServiceError::invalid_input(
            "Not a document-like file (PDF, Office, or SQLite)",
        ));
    }
    let kind = DocumentKind::from_mime(handle.mime.as_deref().unwrap_or("")).ok_or_else(|| {
        FileServiceError::invalid_input("Not a document-like file (PDF, Office, or SQLite)")
    })?;
    if handle.size == 0 {
        return Err(FileServiceError::invalid_input("Empty file"));
    }
    if handle.size > MAX_DOCUMENT_PREVIEW_BYTES {
        return Err(FileServiceError::invalid_input(format!(
            "Document preview is limited to {} MB",
            MAX_DOCUMENT_PREVIEW_BYTES / (1024 * 1024)
        )));
    }
    let bytes = read_inline_preview_bytes_for_file(&mut context, file_id, handle.size)?;
    match kind {
        DocumentKind::Pdf => preview_pdf(&bytes),
        DocumentKind::Docx => preview_office_part(&bytes, kind, office_docx_lines),
        DocumentKind::Xlsx => preview_xlsx(&bytes),
        DocumentKind::Pptx => preview_pptx(&bytes),
        DocumentKind::Sqlite => preview_sqlite(&bytes),
    }
}

fn preview_pdf(bytes: &[u8]) -> Result<DocumentPreview, FileServiceError> {
    let doc = lopdf::Document::load_mem(bytes)
        .map_err(|error| FileServiceError::invalid_input(format!("PDF parse failed: {error}")))?;
    let page_numbers = doc.get_pages().keys().copied().collect::<Vec<_>>();
    let mut sections = Vec::new();
    for (index, page_number) in page_numbers.iter().take(MAX_PDF_PAGES).enumerate() {
        let text = doc.extract_text(&[*page_number]).unwrap_or_default();
        sections.push(DocumentSection {
            title: format!("Page {}", index + 1),
            lines: bounded_lines(&text),
            table: None,
        });
    }
    let truncated = page_numbers.len() > MAX_PDF_PAGES;
    Ok(DocumentPreview {
        kind: DocumentKind::Pdf.as_str().to_string(),
        summary: format!("{} pages", page_numbers.len()),
        sections,
        truncated,
        warnings: Vec::new(),
    })
}

fn preview_sqlite(bytes: &[u8]) -> Result<DocumentPreview, FileServiceError> {
    super::sqlite_preview::preview_sqlite_document(bytes)
        .map_err(|error| FileServiceError::invalid_input(error.to_string()))
}

pub(crate) fn bounded_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(MAX_SECTION_LINES)
        .map(bounded_line)
        .collect()
}

pub(crate) fn bounded_line(line: &str) -> String {
    bounded_line_with_status(line).0
}

pub(crate) fn bounded_line_with_status(line: &str) -> (String, bool) {
    let mut characters = line.trim().chars();
    let bounded = characters.by_ref().take(MAX_LINE_CHARS).collect();
    (bounded, characters.next().is_some())
}

#[cfg(test)]
#[path = "../../../tests/unit/file_service/document.rs"]
mod tests;
