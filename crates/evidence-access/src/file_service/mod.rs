//! File browsing, metadata routing, preview, and extraction services.

mod block_filesystem;
mod bound_header;
pub use bound_header::BoundEvidenceReaderResolver;
mod browse;
pub(crate) mod btrfs_adapter;
mod candidate_reader;
mod catalog_browse;
pub use candidate_reader::open_image_candidate;
pub mod catalog_entry;
pub mod catalog_walk;
pub(crate) mod cephfs_adapter;
mod checkpointed_enumeration;
mod data_source_derivation;
mod data_sources;
mod derived_filesystem;
mod enumeration;
mod error;
mod extraction;
mod file_graph;
pub mod filesystem_locators;
mod filesystem_range;
mod fjall_read;
pub use fjall_read::record_to_domain;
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
pub use viewer::{preview_lvm_identity_from_datasource, PreviewLvmIdentity};
mod visibility;

pub use block_filesystem::{open_block_filesystem, open_filesystem_at_candidate};
mod native_filesystem;
pub(crate) mod registered_partition;
pub use browse::{
    get_file_children_lazy, get_file_children_lazy_with_visibility, get_file_jump_context,
    get_file_rows_for_request, get_file_tree_real, get_file_tree_real_with_visibility,
};
pub use checkpointed_enumeration::replace_placeholder_root_checkpointed;
pub use data_sources::{
    get_recent_objects_for_case, get_recent_objects_real, rename_data_source_real,
};
pub use enumeration::enumerate_filesystem_with_root_name_and_cancel_with_catalog;
pub use enumeration::{
    enumerate_filesystem, enumerate_filesystem_with_root_name,
    enumerate_filesystem_with_root_name_and_cancel, EnumerationStats,
};
pub use error::FileServiceError;
pub use extraction::{
    extract_file_for_case_with_audit, extract_file_to_destination,
    extract_file_to_destination_for_case, extract_file_to_destination_for_case_with_bitlocker,
    extract_file_to_destination_for_case_with_bitlocker_and_progress,
    prepare_case_export_destination, prepare_case_managed_export_destination,
    record_file_extraction_audit, CaseFileExtractionRequest, FileExtractionDestinationScope,
    FileExtractionProgressCallback, FileExtractionProgressPhase, FileExtractionProgressUpdate,
};
pub use file_graph::populate_file_graph_for_data_source;
pub use filesystem_range::open_filesystem_range_file;
pub use metadata::preview_sessions::{
    close_preview_session_for_case, invalidate_preview_source, open_preview_session_for_case,
    open_preview_session_for_case_with_bitlocker, preview_session_file_id,
    preview_session_metadata, read_preview_session_bytes_for_case,
    read_preview_session_media_range_for_case,
    read_preview_session_media_range_for_case_with_bitlocker, read_preview_session_range_for_case,
    read_preview_session_range_for_case_with_bitlocker,
};
pub use metadata::source_bitlocker::{
    document_preview_for_source_case_with_bitlocker, image_metadata_for_source_case_with_bitlocker,
    image_preview_for_source_case_with_bitlocker, image_steg_for_source_case_with_bitlocker,
    media_preview_plan_for_source_case_with_bitlocker,
    read_file_range_for_source_case_with_bitlocker, text_preview_for_source_case_with_bitlocker,
};
pub use metadata::source_extraction::extract_file_to_managed_destination_for_case;
pub use metadata::source_routing::open_source_for_file_id;
pub use metadata::source_routing::{
    browse_registry_key_for_case, document_preview_for_source_case, get_data_source_for_case,
    get_data_sources_for_case, get_file_children_for_case, get_file_jump_context_for_case,
    get_file_metadata_for_case, get_file_rows_for_case, get_file_tree_for_case,
    image_metadata_for_source_case, image_preview_for_source_case, inspect_ntfs_file_for_case,
    list_file_entries_page_for_case, media_preview_plan_for_source_case,
    media_range_for_source_case, open_file_handle_for_case, read_file_range_for_source_case,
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
pub use source_read::{SourceReadContext, SourceReadFileHint, SourceReadSession};
pub use viewer::image_structure::{
    analyze_image, to_dto as image_analysis_to_dto, ExifBlockReport, ExifFields,
    ImageAnalysisReport, ImageAnalysisStatus, ImageAnalyzeOptions, ImageByteSource, ImageFinding,
    ImageFormat, ImageIssueSeverity, ImageSegmentReport, ImageStructureError, ImageStructureHashes,
    ImageStructureReport, ImageWarning, SeekableSource, ANALYSIS_SCAN_LIMIT, BUFFER_FALLBACK_LIMIT,
};
pub use viewer::{
    clear_e01_reader_cache, clear_e01_reader_cache_for_case, get_file_path_for_entry,
    image_preview_for_file, media_preview_plan_for_file, media_range_for_file,
    open_file_content_by_id, open_file_handle_real, read_file_bytes_for_case,
    read_file_header_by_id, read_file_range_for_case, read_preview_bytes_for_file,
    safe_relative_path, scan_chunks, scan_preview_session_bytes, skip_reader_bytes,
    text_preview_for_file, FileHeaderReadCache, HexScanOutcome, HexScanProgress,
    HexScanSessionRequest, MediaPreviewPlan, HEX_SCAN_CHUNK_BYTES,
};
pub use viewer::{
    entry_image_path_candidates, open_candidate_block_reader_with_lvm_cache,
    open_host_evidence_reader, preview_partition_candidate_from_record, LvmPoolRequestCache,
    PreviewDescriptor, PreviewPartitionCandidate, RangeContentReader,
};

#[cfg(test)]
#[path = "../../tests/unit/file_service/core.rs"]
mod tests;
