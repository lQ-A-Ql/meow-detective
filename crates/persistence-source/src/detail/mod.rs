//! Private record persistence shared by source repositories.

mod read;
mod write;

pub(crate) use crate::control::identity::{require_owner, source_id};
pub(crate) use crate::repositories::record_mapping::{
    artifact_record, file_entry, file_record, timeline_record,
};
pub(crate) use crate::runtime::{open_store, open_store_for_write, require_source_store};
pub use read::partition_index;
pub use write::{
    assign_partition_index_to_subtree, set_partition_index, update_catalog_parent,
    update_catalog_path, upsert_artifacts, upsert_files, upsert_files_with_partition,
    upsert_timeline,
};
