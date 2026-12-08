//! File browsing, preview, media, and extraction commands.

mod bitlocker;
mod browse;
mod extract;
mod extract_progress;
mod hex_search;
mod media;
mod ntfs;
pub(crate) mod preview;
mod recovery;
mod registry;
mod support;
mod viewer;

pub use bitlocker::{
    cancel_bitlocker_dictionary_attack, forget_persisted_bitlocker_key,
    get_bitlocker_dictionary_attack_status, import_unlocked_bitlocker_catalog,
    inspect_bitlocker_volume, lock_bitlocker_volume, restore_persisted_bitlocker_key,
    start_bitlocker_dictionary_attack, unlock_bitlocker_with_memory_image,
    unlock_bitlocker_with_password, unlock_bitlocker_with_recovery_password,
};
pub use browse::{
    get_file_children_request, get_file_jump_context, get_file_metadata, get_file_rows_request,
    get_file_tree_request, list_local_disks,
};
pub use extract::extract_file;
pub use hex_search::{cancel_hex_search, get_hex_search_status, start_hex_search};
pub use media::get_media_url;
pub use ntfs::inspect_ntfs_file;
pub use preview::{
    analyze_image_steg, get_document_preview, get_image_metadata, get_image_preview,
    get_text_preview,
};
pub use recovery::{
    export_deleted_recovery, list_deleted_recoveries, read_deleted_recovery_range,
    run_deleted_recovery, search_deleted_recoveries_by_hash,
};
pub use registry::browse_registry_key;
pub use viewer::{close_file_handle, open_file_handle_request, read_file_range};

#[cfg(test)]
#[path = "../../tests/unit/commands/file_commands/mod.rs"]
mod tests;
