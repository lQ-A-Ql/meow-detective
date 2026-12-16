//! Capability-checked source detail persistence.

use crate::session::{write_conn, SourceReadAccess, SourceWriteAccess};
use domain::FileEntry;
use persistence_sqlite::DbResult;

pub fn partition_index(
    access: &(impl SourceReadAccess + ?Sized),
    record_id: &str,
) -> DbResult<Option<usize>> {
    super::read::partition_index_from_access(access, record_id)
}

pub fn set_partition_index(
    access: &(impl SourceWriteAccess + ?Sized),
    record_id: &str,
    partition: usize,
) -> DbResult<bool> {
    super::set_partition_index_raw(write_conn(access), record_id, partition)
}

pub fn assign_partition_index_to_subtree(
    access: &(impl SourceWriteAccess + ?Sized),
    root_id: &str,
    partition: usize,
) -> DbResult<Option<usize>> {
    super::assign_partition_index_to_subtree_raw(write_conn(access), root_id, partition)
}

pub fn update_catalog_path(
    access: &(impl SourceWriteAccess + ?Sized),
    record_id: &str,
    path: &str,
    source_id: &str,
) -> DbResult<bool> {
    super::update_catalog_path_raw(write_conn(access), record_id, path, source_id)
}

pub fn update_catalog_parent(
    access: &(impl SourceWriteAccess + ?Sized),
    record_id: &str,
    parent_id: Option<String>,
    source_id: &str,
) -> DbResult<bool> {
    super::update_catalog_parent_raw(write_conn(access), record_id, parent_id, source_id)
}

pub fn upsert_files_with_partition(
    access: &(impl SourceWriteAccess + ?Sized),
    entries: &[FileEntry],
    partition_index: usize,
) -> DbResult<bool> {
    super::upsert_files_with_partition_raw(write_conn(access), entries, partition_index)
}
