//! File browsing, metadata routing, preview, and extraction services.

mod block_filesystem;
mod bound_header;
pub use bound_header::BoundEvidenceReaderResolver;
mod browse;
pub(crate) mod btrfs_adapter;
mod candidate_reader;
pub(crate) use candidate_reader::open_candidate_block_reader;
pub use candidate_reader::{open_candidate_block_reader_with_lvm_cache, open_image_candidate};
pub(crate) mod catalog_entry;
pub(crate) mod catalog_walk;
pub(crate) mod cephfs_adapter;
mod checkpointed_enumeration;
mod data_source_derivation;
mod data_sources;
mod derived_filesystem;
mod enumeration;
mod error;
mod extraction;
mod file_binding;
pub use file_binding::bind_file_content_scope;
mod file_graph;
pub(crate) mod filesystem_locators;
mod filesystem_range;
mod linux_root_mounts;
pub use linux_root_mounts::{matches_linux_root_spec, root_entries as linux_root_mount_entries};
mod metadata;
mod parallel_enumeration;
mod partition_identity;
mod partition_roots;
mod preview_runtime;
mod source_read;
mod source_run;
mod viewer;
mod visibility;

pub use block_filesystem::open_block_filesystem;
mod native_filesystem;
pub(crate) mod registered_partition;
pub(crate) use browse::get_file_jump_context;
pub use browse::{
    get_file_children_lazy, get_file_children_lazy_with_visibility, get_file_rows_for_request,
    get_file_tree_real, get_file_tree_real_with_visibility,
};
pub use catalog_entry::{child, extension, visibility};
pub use catalog_walk::{
    progress_percent, with_catalog_walk, CatalogWalker, FilesystemFactory, WalkReader, WalkSettings,
};
pub use checkpointed_enumeration::replace_placeholder_root_checkpointed;
pub use data_sources::{get_recent_objects_for_case, rename_data_source_real};
pub use enumeration::enumerate_filesystem_with_root_name_and_cancel_with_catalog;
pub use enumeration::{
    enumerate_filesystem, enumerate_filesystem_with_root_name,
    enumerate_filesystem_with_root_name_and_cancel, EnumerationStats,
};
pub use error::{EvidenceSessionError, FileServiceError};
pub use extraction::{
    extract_file_for_case_with_audit, extract_file_to_destination_for_case,
    extract_file_to_destination_for_case_with_bitlocker,
    extract_file_to_destination_for_case_with_bitlocker_and_progress,
    prepare_case_export_destination, prepare_case_managed_export_destination,
    record_file_extraction_audit, CaseFileExtractionRequest, FileExtractionDestinationScope,
    FileExtractionProgressCallback, FileExtractionProgressPhase, FileExtractionProgressUpdate,
};
pub use file_graph::populate_file_graph_for_data_source;
pub use filesystem_locators::{
    derived_filesystem_locator_scope, persist_filesystem_locators, preview_candidate_for_locator,
};
pub use filesystem_range::open_filesystem_range_file;
pub use metadata::preview_sessions::{
    close_preview_session_for_case, invalidate_preview_source, open_preview_session_for_case,
    open_preview_session_for_case_with_bitlocker, preview_session_binding,
    preview_session_metadata, read_bound_preview_session_range_for_case,
    read_preview_session_bytes_for_case,
};
pub use metadata::resolve_managed_export_destination;
pub use metadata::source_bitlocker::read_file_range_for_source_case_with_bitlocker;
pub use metadata::source_routing::open_source_for_file_id;
pub use metadata::source_routing::resolve_catalog_file_reference;
pub use metadata::source_routing::{
    get_data_source_for_case, get_data_sources_for_case, get_file_children_for_case,
    get_file_children_for_directory_ref, get_file_jump_context_for_case,
    get_file_metadata_for_case, get_file_metadata_for_ref, get_file_rows_for_case,
    get_file_rows_for_directory_ref, get_file_rows_for_source_case, get_file_tree_for_case,
    inspect_ntfs_file_for_case, list_file_entries_page_for_case,
    read_preview_bytes_for_source_case, text_preview_for_source_case,
};
pub use native_filesystem::open_source_filesystem;
pub use parallel_enumeration::enumerate_partition_parallel_with_readers;
pub use partition_roots::partition_placeholder_status;
pub use partition_roots::{
    insert_partition_placeholder_root, remove_partition_placeholder_root,
    replace_placeholder_root_with_real, replace_placeholder_root_with_real_and_cancel,
};
pub use preview_runtime::{PreviewRuntimeRegistry, PreviewRuntimeStats};
mod session_preview;
pub use session_preview::{
    document_preview_for_session, image_metadata_for_session, image_preview_for_session,
    image_steg_for_session, media_preview_for_session, ntfs_for_session, text_preview_for_session,
};
pub use source_read::{
    source_read_session_reservation, SourceReadContext, SourceReadFileHint, SourceReadSession,
};
pub use viewer::image_structure::{
    analyze_image, ExifBlockReport, ExifFields, ImageAnalysisReport, ImageAnalysisStatus,
    ImageAnalyzeOptions, ImageByteSource, ImageFinding, ImageFormat, ImageIssueSeverity,
    ImageSegmentReport, ImageStructureError, ImageStructureHashes, ImageStructureReport,
    ImageWarning, SeekableSource, ANALYSIS_SCAN_LIMIT, BUFFER_FALLBACK_LIMIT,
};
pub use viewer::{
    clear_e01_reader_cache, clear_e01_reader_cache_for_case, get_file_path_for_entry,
    media_preview_plan_for_file, open_file_content_by_id, open_file_handle_real,
    read_file_bytes_for_case, read_file_header_by_id, read_file_range_for_case, safe_relative_path,
    scan_chunks, scan_preview_session_bytes, skip_reader_bytes, FileHeaderReadCache,
    HexScanOutcome, HexScanProgress, HexScanSessionRequest, MediaPreviewPlan, HEX_SCAN_CHUNK_BYTES,
};
pub use viewer::{
    entry_image_path_candidates, open_host_evidence_reader,
    preview_partition_candidate_from_record, PreviewDescriptor, PreviewPartitionCandidate,
    RangeContentReader,
};

#[cfg(test)]
#[path = "../../tests/unit/file_service/core.rs"]
mod tests;
