use domain::{EntryType, FileEntry, FileEntryId};
use persistence_source::repositories::file_repo::FileRepo;
use rusqlite::Connection;
use transport::{commands::GetFileJumpContextRequest, dto::FileJumpContextDto};

use crate::file_service::{
    metadata::{
        lookup::{file_entry_to_dto, file_entry_to_tree_node},
        sorting::{file_sort_direction, file_sort_key},
    },
    FileServiceError,
};

const JUMP_CONTEXT_MAX_ANCESTOR_DEPTH: usize = 256;

pub fn get_file_jump_context(
    conn: &Connection,
    request: &GetFileJumpContextRequest,
) -> Result<FileJumpContextDto, FileServiceError> {
    let mut request = request.clone();
    request.validate().map_err(FileServiceError::InvalidInput)?;
    let repo = FileRepo::new(conn);
    let target = repo
        .find_by_id(&FileEntryId(request.file_id.clone()))?
        .ok_or_else(|| FileServiceError::not_found("file not found"))?;
    let directory = resolve_jump_directory(&repo, &target)?
        .ok_or_else(|| FileServiceError::not_found("directory not found"))?;

    let requires_show_hidden =
        target.hidden || target.system || directory.hidden || directory.system;
    let effective_show_hidden = request.show_hidden || requires_show_hidden;
    let (ancestor_directories, ancestors_complete) =
        repo.find_ancestor_chain(&directory.id, JUMP_CONTEXT_MAX_ANCESTOR_DEPTH)?;
    let ancestor_directory_ids = ancestor_directories
        .iter()
        .map(|entry| entry.id.0.clone())
        .collect::<Vec<_>>();
    let ancestor_nodes = ancestor_directories
        .iter()
        .enumerate()
        .map(|(depth, entry)| file_entry_to_tree_node(entry, depth as u32, Some(true)))
        .collect::<Vec<_>>();
    let index = repo
        .find_entry_position(
            &target,
            effective_show_hidden,
            file_sort_key(request.sort_key),
            file_sort_direction(request.sort_direction),
        )?
        .ok_or_else(|| FileServiceError::not_found("target is absent from the directory"))?;
    let row_offset = (index / request.page_limit as u64) * request.page_limit as u64;

    Ok(FileJumpContextDto {
        target: file_entry_to_dto(&target),
        directory: file_entry_to_dto(&directory),
        ancestor_directory_ids,
        ancestor_nodes,
        ancestors_complete,
        row_offset,
        requires_show_hidden,
    })
}

fn resolve_jump_directory(
    repo: &FileRepo<'_>,
    target: &FileEntry,
) -> Result<Option<FileEntry>, FileServiceError> {
    if target.entry_type == EntryType::Directory {
        return Ok(Some(target.clone()));
    }
    let Some(parent) = target.parent_id.as_ref() else {
        return Ok(None);
    };
    Ok(repo.find_by_id(parent)?.filter(FileEntry::is_directory))
}
