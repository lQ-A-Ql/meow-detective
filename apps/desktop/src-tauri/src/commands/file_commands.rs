//! File browsing, preview, media, and extraction commands.

mod browse;
mod extract;
mod extract_progress;
mod media;
mod ntfs;
mod preview;
mod support;
mod viewer;

pub use browse::{
    get_file_children_request, get_file_jump_context, get_file_metadata, get_file_rows_request,
    get_file_tree_request,
};
pub use extract::extract_file;
pub use media::get_media_url;
pub use ntfs::inspect_ntfs_file;
pub use preview::{
    analyze_image_steg, get_document_preview, get_image_metadata, get_image_preview,
    get_text_preview,
};
pub use viewer::{close_file_handle, open_file_handle_request, read_file_range};

#[cfg(test)]
#[path = "../../tests/unit/commands/file_commands/mod.rs"]
mod tests;
