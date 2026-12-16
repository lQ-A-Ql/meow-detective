use domain::{
    evidence_lineage::GenerationRef,
    file_catalog::{FileJumpContext, FileJumpRequest},
};
use domain::{EntryType, FileEntry, FileEntryId};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_source::SourceReadAccess;

use crate::file_service::{
    metadata::{
        lookup::{file_entry_to_row, file_entry_to_tree_node},
        sorting::{file_sort_direction, file_sort_key},
    },
    FileServiceError,
};

const JUMP_CONTEXT_MAX_ANCESTOR_DEPTH: usize = 256;

pub fn get_file_jump_context(
    conn: &(impl SourceReadAccess + ?Sized),
    request: &FileJumpRequest,
    generation: &GenerationRef,
) -> Result<FileJumpContext, FileServiceError> {
    if request.page_limit == 0 || request.page_limit > 500 {
        return Err(FileServiceError::invalid_input(
            "invalid directory page length",
        ));
    }
    let read = conn.read();
    let repo = FileRepo::new(&read);
    let target = repo
        .find_by_id(&FileEntryId(
            request
                .file_ref
                .local_id()
                .ok_or_else(|| FileServiceError::invalid_input("file entry is missing"))?
                .to_owned(),
        ))?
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
        .map(|(depth, entry)| file_entry_to_tree_node(entry, depth as u32, Some(true), generation))
        .collect::<Result<Vec<_>, _>>()?;
    let index = repo
        .find_entry_position(
            &target,
            effective_show_hidden,
            file_sort_key(request.sort_key),
            file_sort_direction(request.sort_direction),
        )?
        .ok_or_else(|| FileServiceError::not_found("target is absent from the directory"))?;
    let row_offset = (index / request.page_limit as u64) * request.page_limit as u64;

    Ok(FileJumpContext {
        target: file_entry_to_row(&target, generation)?,
        directory: file_entry_to_row(&directory, generation)?,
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
