//! Source-routing entry points that resolve case-scoped requests to the
//! per-data-source databases within a case.

mod browse;
mod data_source_summary;
mod digests;
mod file_metadata;
mod file_page;
mod ntfs_inspector;
mod preview;
mod shared;

pub use browse::{
    get_file_children_for_case, get_file_children_for_directory_ref,
    get_file_jump_context_for_case, get_file_rows_for_case, get_file_tree_for_case,
};
pub use data_source_summary::{get_data_source_for_case, get_data_sources_for_case};
pub use file_metadata::{get_file_metadata_for_case, get_file_metadata_for_ref};
pub use file_page::{
    get_file_rows_for_directory_ref, get_file_rows_for_source_case, list_file_entries_page_for_case,
};
pub use ntfs_inspector::inspect_ntfs_file_for_case;
pub use ntfs_inspector::inspect_ntfs_for_context;
pub use preview::{read_preview_bytes_for_source_case, text_preview_for_source_case};
pub(in crate::file_service::metadata) use shared::open_source_for_data_source;
pub(crate) use shared::{bind_catalog_file_scope, catalog_scope};
pub use shared::{open_source_for_file_id, resolve_catalog_file_reference};

#[cfg(test)]
#[path = "../../../../tests/unit/file_service/source_routing.rs"]
mod tests;
