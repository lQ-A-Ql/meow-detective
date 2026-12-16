//! Private record persistence shared by source repositories.

mod access;
mod atomic;
pub(crate) use atomic::AtomicWrite;
mod read;
mod write;

pub(crate) use crate::control::identity::{require_owner as require_owner_raw, source_id_raw};
pub(crate) use crate::repositories::record_mapping::{
    artifact_record, file_entry, file_record, timeline_record,
};
pub(crate) use crate::runtime::{open_store_for_write_raw, open_store_raw};
pub use access::{
    assign_partition_index_to_subtree, partition_index, set_partition_index, update_catalog_parent,
    update_catalog_path, upsert_files_with_partition,
};
pub(crate) use write::{
    assign_partition_index_to_subtree_raw, set_partition_index_raw, update_catalog_parent_raw,
    update_catalog_path_raw, upsert_artifacts_raw, upsert_files_raw,
    upsert_files_with_partition_raw, upsert_timeline_raw,
};
