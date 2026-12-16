//! File handle opening and host-path resolution for logical directories.

use crate::file_service::viewer::{
    descriptor_file_entry, descriptor_for_file_with_cache, safe_relative_path,
    validate_readable_file_entry, PreviewReadContext, FILE_HANDLE_PREFIX,
};
use crate::file_service::{metadata::lookup::mime_for_entry, FileServiceError};
use domain::evidence_io::{FileHandleInfo, FilePreviewKind};
use domain::FileEntryId;
use persistence_source::repositories::file_repo::FileRepo;
use persistence_source::SourceReadAccess;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DetectedPreview {
    pub(crate) kind: FilePreviewKind,
    pub(crate) mime: &'static str,
}

pub(crate) fn detect_preview_for_file<C>(
    context: &mut C,
    file_id: &str,
) -> Result<Option<DetectedPreview>, FileServiceError>
where
    C: PreviewReadContext,
{
    let bytes = super::read_file_header_with_context(
        context,
        &FileEntryId(file_id.to_string()),
        evidence_core::MAGIC_HEADER_LIMIT,
    )?;
    let Some(magic) = infrastructure::file_magic::detect_preview(&bytes) else {
        return Ok(None);
    };
    let kind = match magic.file_type {
        "JPEG" | "PNG" | "GIF" | "BMP" | "WEBP" | "ICO" => FilePreviewKind::Image,
        "TIFF" => FilePreviewKind::ImageMetadataOnly,
        "MP4" | "MKV" | "AVI" => FilePreviewKind::Video,
        "MP3" | "M4A" | "WAV" | "FLAC" | "OGG" => FilePreviewKind::Audio,
        "PDF" | "DOCX" | "XLSX" | "PPTX" | "SQLite" => FilePreviewKind::Document,
        _ => return Ok(None),
    };
    Ok(Some(DetectedPreview {
        kind,
        mime: magic.mime,
    }))
}

pub fn open_file_handle_real<C>(
    mut context: C,
    file_id: &str,
) -> Result<FileHandleInfo, FileServiceError>
where
    C: PreviewReadContext,
{
    if context.case_id().is_empty() {
        return open_file_handle_uncached(&context.conn(), file_id);
    }

    let descriptor =
        descriptor_for_file_with_cache(&mut context, &FileEntryId(file_id.to_string()))?;
    let detected = detect_preview_for_file(&mut context, file_id)?;
    let mime = detected
        .as_ref()
        .map(|value| value.mime.to_string())
        .or(descriptor.mime);

    Ok(FileHandleInfo {
        handle_id: format!("{FILE_HANDLE_PREFIX}{}", descriptor.file_id),
        size: descriptor.size,
        mime,
        preview_kind: detected.as_ref().map(|value| value.kind),
    })
}

pub(crate) fn open_file_handle_uncached(
    conn: &(impl SourceReadAccess + ?Sized),
    file_id: &str,
) -> Result<FileHandleInfo, FileServiceError> {
    let repo = FileRepo::new(conn);
    let entry = repo
        .find_by_id(&FileEntryId(file_id.to_string()))?
        .ok_or_else(|| FileServiceError::not_found("File not found"))?;

    validate_readable_file_entry(conn, &entry)?;
    let mut read_conn = conn;
    let detected = detect_preview_for_file(&mut read_conn, file_id)?;
    let mime = detected
        .as_ref()
        .map(|value| value.mime.to_string())
        .or_else(|| mime_for_entry(&entry));

    Ok(FileHandleInfo {
        handle_id: format!("{FILE_HANDLE_PREFIX}{}", entry.id.0),
        size: entry.size.unwrap_or(0),
        mime,
        preview_kind: detected.as_ref().map(|value| value.kind),
    })
}

pub fn get_file_path_for_entry<C>(
    mut context: C,
    file_id: &str,
) -> Result<PathBuf, FileServiceError>
where
    C: PreviewReadContext,
{
    if !context.case_id().is_empty() {
        let descriptor =
            descriptor_for_file_with_cache(&mut context, &FileEntryId(file_id.to_string()))?;
        if descriptor.source_kind != "logical_directory" {
            return Err(FileServiceError::other(
                "File path only available for logical directories",
            ));
        }

        let entry = descriptor_file_entry(&descriptor);
        return resolve_logical_file_path(&descriptor.source_path, &entry);
    }

    let connection = context.conn();
    let repo = FileRepo::new(&connection);
    let entry = repo
        .find_by_id(&FileEntryId(file_id.to_string()))?
        .ok_or_else(|| FileServiceError::not_found("File not found"))?;
    validate_readable_file_entry(&context.conn(), &entry)?;

    let (kind, source_path) = repo
        .find_data_source_location(&entry.data_source_id)?
        .ok_or_else(|| FileServiceError::not_found("Data source not found"))?;

    if kind == "logical_directory" {
        resolve_logical_file_path(&source_path, &entry)
    } else {
        Err(FileServiceError::other(
            "File path only available for logical directories",
        ))
    }
}

fn resolve_logical_file_path(
    source_path: &str,
    entry: &domain::FileEntry,
) -> Result<PathBuf, FileServiceError> {
    let root = PathBuf::from(source_path).canonicalize()?;
    let relative_path = safe_relative_path(&entry.path)?;
    let full_path = root.join(&relative_path);

    let mut check_path = PathBuf::new();
    for component in full_path.components() {
        check_path.push(component);
        if check_path.is_symlink() {
            return Err(FileServiceError::other(
                "Symlink detected in logical source path - rejected for security",
            ));
        }
    }

    let canonical = full_path.canonicalize()?;

    if !canonical.starts_with(&root) {
        return Err(FileServiceError::path_traversal(
            "File path escapes data source root",
        ));
    }

    if !canonical.is_file() {
        return Err(FileServiceError::other(
            "File entry does not point to a regular file",
        ));
    }

    Ok(canonical)
}
