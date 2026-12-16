use crate::file_service::{
    metadata::lookup::{file_entry_to_tree_node, file_entry_to_tree_node_with_partition_hint},
    partition_roots::{
        directory_depth, looks_like_raw_fs_root_name, normalized_bare_root_name_from_partitions,
    },
    FileServiceError,
};
use domain::{
    evidence_lineage::GenerationRef,
    file_catalog::{FileChildrenPage, FileTreeNode},
};
use domain::{EntryType, FileEntryId};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_source::SourceReadAccess;

use crate::partition_query_service::PartitionQueryRepo as PartitionRepo;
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
