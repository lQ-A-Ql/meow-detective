use crate::file_service::partition_roots::{
    looks_like_partition_root_name, partition_placeholder_status,
};
use crate::file_service::FileServiceError;
use domain::evidence_lineage::{EvidenceRef, GenerationRef};
use domain::file_catalog::{FileEntryRow, FileTreeNode};
use domain::{EntryType, FileEntry};

pub(crate) fn file_entry_to_row(
    entry: &FileEntry,
    generation: &GenerationRef,
) -> Result<FileEntryRow, FileServiceError> {
    if entry.data_source_id.0 != generation.source_revision().source_id {
        return Err(FileServiceError::security(
            "catalog entry belongs to another source",
        ));
    }
    let evidence_ref = EvidenceRef::file(generation.clone(), entry.id.clone())
        .map_err(|error| FileServiceError::invalid_input(error.to_string()))?;
    Ok(FileEntryRow {
        id: entry.id.0.clone(),
        parent_id: entry.parent_id.as_ref().map(|p| p.0.clone()),
        path: entry.path.clone(),
        name: entry.name.clone(),
        entry_type: match entry.entry_type {
            EntryType::File => "file".to_string(),
            EntryType::Directory => "directory".to_string(),
        },
        size: entry.size,
        ext: entry.ext.clone(),
        deleted: entry.deleted,
        hidden: entry.hidden,
        system: entry.system,
        read_only: entry.read_only,
        archive: entry.archive,
        unix_mode: entry.unix_mode,
        encrypted: entry.encrypted,
        created_at: entry.created_at.map(|dt| dt.to_rfc3339()),
        modified_at: entry.modified_at.map(|dt| dt.to_rfc3339()),
        accessed_at: entry.accessed_at.map(|dt| dt.to_rfc3339()),
        changed_at: entry.changed_at.map(|dt| dt.to_rfc3339()),
        hash_sha256: entry.hash_sha256.clone(),
        evidence_ref,
    })
}

pub(crate) fn file_entry_to_tree_node(
    entry: &FileEntry,
    depth: u32,
    has_children: Option<bool>,
    generation: &GenerationRef,
) -> Result<FileTreeNode, FileServiceError> {
    file_entry_to_tree_node_with_partition_hint(entry, depth, has_children, false, generation)
}

pub(crate) fn file_entry_to_tree_node_with_partition_hint(
    entry: &FileEntry,
    depth: u32,
    has_children: Option<bool>,
    force_partition_root: bool,
    generation: &GenerationRef,
) -> Result<FileTreeNode, FileServiceError> {
    if entry.data_source_id.0 != generation.source_revision().source_id {
        return Err(FileServiceError::security(
            "catalog entry belongs to another source",
        ));
    }
    let evidence_ref = EvidenceRef::file(generation.clone(), entry.id.clone())
        .map_err(|error| FileServiceError::invalid_input(error.to_string()))?;
    let (node_type, status) = if let Some(partition_status) = partition_placeholder_status(entry) {
        ("partition".to_string(), Some(partition_status.to_string()))
    } else if force_partition_root || (depth == 0 && looks_like_partition_root_name(&entry.name)) {
        ("partition".to_string(), Some("ready".to_string()))
    } else {
        ("directory".to_string(), None)
    };

    Ok(FileTreeNode {
        id: entry.id.0.clone(),
        name: entry.name.clone(),
        depth,
        has_children: has_children.unwrap_or(entry.entry_type == EntryType::Directory),
        data_source_id: Some(entry.data_source_id.0.clone()),
        entry_type: Some(match entry.entry_type {
            EntryType::Directory => "directory".to_string(),
            EntryType::File => "file".to_string(),
        }),
        size: entry.size,
        deleted: entry.deleted,
        hidden: entry.hidden,
        system: entry.system,
        encrypted: entry.encrypted,
        node_type: Some(node_type),
        status,
        expanded: Some(depth == 0),
        active: Some(false),
        evidence_ref,
    })
}

pub(crate) fn mime_for_entry(entry: &FileEntry) -> Option<String> {
    let ext = entry.ext.as_deref()?.to_ascii_lowercase();
    let mime = match ext.as_str() {
        "txt" | "log" | "csv" | "md" => "text/plain",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "webp" => "image/webp",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "ogg" => "audio/ogg",
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "sqlite" | "sqlite3" | "db" | "db3" => "application/x-sqlite3",
        _ => "application/octet-stream",
    };
    Some(mime.to_string())
}
