use domain::{
    evidence_lineage::GenerationRef,
    file_catalog::{
        FileChildrenPage, FileJumpContext, FileJumpRequest, FileRowsPage, FileRowsRequest,
        FileTreeNode,
    },
    EntryType, FileEntry, FileEntryId,
};
use persistence_source::{repositories::FileRepo, SourceReadAccess};

use crate::{
    file_service::{
        metadata::{
            lookup::{
                file_entry_to_row, file_entry_to_tree_node,
                file_entry_to_tree_node_with_partition_hint,
            },
            sorting::{file_sort_direction, file_sort_key},
        },
        partition_roots::{
            directory_depth, looks_like_raw_fs_root_name, normalized_bare_root_name_from_partitions,
        },
        FileServiceError,
    },
    partition_query_service::PartitionQueryRepo as PartitionRepo,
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

pub fn get_file_rows_for_request(
    conn: &(impl SourceReadAccess + ?Sized),
    request: &FileRowsRequest,
    generation: &GenerationRef,
) -> Result<FileRowsPage, FileServiceError> {
    if request.limit == 0 || request.limit > 500 {
        return Err(FileServiceError::invalid_input(
            "invalid directory page length",
        ));
    }
    let repo = FileRepo::new(conn);

    let parent_entry = match request.parent_id.as_deref() {
        Some(parent_id) => {
            let parent = repo.find_by_id(&FileEntryId(parent_id.to_string()))?;
            match parent {
                Some(entry) if entry.entry_type == domain::EntryType::Directory => Some(entry),
                _ => {
                    return Ok(FileRowsPage {
                        rows: Vec::new(),
                        total_count: 0,
                        offset: request.offset,
                        limit: request.limit,
                        truncated: false,
                    })
                }
            }
        }
        None => None,
    };
    let parent_id = parent_entry.as_ref().map(|entry| &entry.id);
    let total_count = repo.count_entries_visible(parent_id, request.show_hidden)?;
    let page = repo.find_entries_page_visible_ordered(
        parent_id,
        request.offset,
        request.limit,
        request.show_hidden,
        file_sort_key(request.sort_key),
        file_sort_direction(request.sort_direction),
    )?;

    Ok(FileRowsPage {
        rows: page
            .iter()
            .map(|entry| file_entry_to_row(entry, generation))
            .collect::<Result<_, _>>()?,
        total_count,
        offset: request.offset,
        limit: request.limit,
        truncated: request.offset + (request.limit as u64) < total_count,
    })
}

pub fn get_file_tree_real(
    conn: &(impl SourceReadAccess + ?Sized),
    generation: &GenerationRef,
) -> Result<Vec<FileTreeNode>, FileServiceError> {
    get_file_tree_real_with_visibility(conn, false, generation)
}

pub fn get_file_tree_real_with_visibility(
    conn: &(impl SourceReadAccess + ?Sized),
    show_hidden: bool,
    generation: &GenerationRef,
) -> Result<Vec<FileTreeNode>, FileServiceError> {
    let repo = FileRepo::new(conn);
    let roots = repo.find_root_directories_visible(show_hidden)?;

    let child_counts = repo.has_child_directories_batch_visible(
        &roots.iter().map(|r| &r.id).collect::<Vec<_>>(),
        show_hidden,
    )?;

    let mut partitions_by_ds: PartitionRecordsByDataSource = std::collections::HashMap::new();
    let partition_query = PartitionRepo::new(conn);
    for entry in &roots {
        if !partitions_by_ds.contains_key(&entry.data_source_id.0) {
            let partitions = partition_query.find_by_data_source(&entry.data_source_id.0)?;
            partitions_by_ds.insert(entry.data_source_id.0.clone(), partitions);
        }
    }

    roots
        .iter()
        .map(|entry| {
            let has_children = child_counts.get(&entry.id.0).copied().unwrap_or(false);
            let partitions = partitions_for_entry(&partitions_by_ds, entry);
            if looks_like_raw_fs_root_name(&entry.name) {
                let mut normalized = entry.clone();
                normalized.name = normalized_bare_root_name_from_partitions(entry, partitions);
                file_entry_to_tree_node_with_partition_hint(
                    &normalized,
                    0,
                    Some(has_children),
                    should_mark_root_as_partition(partitions),
                    generation,
                )
            } else {
                file_entry_to_tree_node_with_partition_hint(
                    entry,
                    0,
                    Some(has_children),
                    should_mark_root_as_partition(partitions),
                    generation,
                )
            }
        })
        .collect()
}

type PartitionRecordsByDataSource =
    std::collections::HashMap<String, Vec<crate::partition_query_service::PartitionRecord>>;

fn partitions_for_entry<'a>(
    partitions_by_ds: &'a PartitionRecordsByDataSource,
    entry: &domain::FileEntry,
) -> &'a [crate::partition_query_service::PartitionRecord] {
    partitions_by_ds
        .get(&entry.data_source_id.0)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn should_mark_root_as_partition(
    partitions: &[crate::partition_query_service::PartitionRecord],
) -> bool {
    partitions
        .iter()
        .any(|partition| partition.status != "redirected")
}

pub fn get_file_children_lazy(
    conn: &(impl SourceReadAccess + ?Sized),
    parent_id: &str,
    offset: u64,
    limit: u32,
    generation: &GenerationRef,
) -> Result<FileChildrenPage, FileServiceError> {
    get_file_children_lazy_with_visibility(conn, parent_id, offset, limit, false, generation)
}

pub fn get_file_children_lazy_with_visibility(
    conn: &(impl SourceReadAccess + ?Sized),
    parent_id: &str,
    offset: u64,
    limit: u32,
    show_hidden: bool,
    generation: &GenerationRef,
) -> Result<FileChildrenPage, FileServiceError> {
    let repo = FileRepo::new(conn);
    let parent = match repo.find_by_id(&FileEntryId(parent_id.to_string()))? {
        Some(entry) if entry.entry_type == EntryType::Directory => entry,
        _ => {
            return Ok(FileChildrenPage {
                children: vec![],
                total_count: 0,
                offset,
                limit,
                truncated: false,
            })
        }
    };

    let total_count = repo.count_child_directories_visible(&parent.id, show_hidden)?;
    let children =
        repo.find_child_directories_page_visible(&parent.id, offset, limit, show_hidden)?;
    let child_depth = directory_depth(&parent).saturating_add(1);

    let child_counts = repo.has_child_directories_batch_visible(
        &children.iter().map(|c| &c.id).collect::<Vec<_>>(),
        show_hidden,
    )?;

    let child_nodes = children
        .iter()
        .map(|entry| {
            let has_children = child_counts.get(&entry.id.0).copied().unwrap_or(false);
            file_entry_to_tree_node(entry, child_depth, Some(has_children), generation)
        })
        .collect::<Result<_, _>>()?;

    Ok(FileChildrenPage {
        children: child_nodes,
        total_count,
        offset,
        limit,
        truncated: offset + (limit as u64) < total_count,
    })
}
