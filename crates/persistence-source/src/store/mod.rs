//! Engine-agnostic source detail storage facade.
//!
//! Business crates consume typed record stores, read snapshots, generation lifecycle helpers,
//! metadata facades, and recovery scans through this module without depending on raw keyspace,
//! key-encoding, or envelope mechanics.

pub(crate) mod analysis_baseline;
mod durability;
pub(crate) mod generation;
pub(crate) mod meta;
pub(crate) mod meta_records;
mod recovery;

pub use analysis_baseline::{
    classify_meta_key, clear_unconfirmed_analysis_outputs, merge_new_metadata,
    merge_retained_metadata, AnalysisBaselineError, SourceMetaOwnership,
};
pub use generation::{
    clone_catalog_generation_default, clone_catalog_generation_from_read_default,
    clone_verified_generation_default, clone_verified_generation_from_read_default,
    has_generation_manifest, has_generation_markers, open_store_default,
    read_generation_seal_bytes, read_generation_seal_bytes_from_read,
    replace_timeline_by_parser_prefix_parallel,
};
pub use meta::{
    ensure_projection_building, has_report_summary, is_catalog_projection_published,
    is_timeline_projection_complete, linux_summary_page_key, linux_summary_static_key,
    mark_catalog_projection_seeded, publish_search_projection_marker,
    publish_source_projection_complete, read_summary_cache_raw, report_summary_key,
    verify_bitlocker_catalog_marker, write_bitlocker_catalog_marker, write_report_summary,
    write_summary_cache_raw,
};
pub use meta_records::{
    read_meta_record, scan_meta_records_by_prefix, write_meta_record_idempotent,
    write_meta_records_batch, write_meta_records_batch_idempotent, MetaBatchEntry, MetaKeySegment,
    MetaRecord, MetaRecordPage, MetaWriteOutcome,
};

pub use durability::WriteDurability;
pub use persistence_fjall::FjallStorageError as StorageError;
pub use persistence_fjall::{
    pin_verified_immutable_catalog, publish_source_generation, read_source_generation_manifest,
    read_source_generation_manifest_at_path, replace_source_generation,
    replace_source_generation_with_control, seal_source_generation_with_control,
    source_generation_catalog_path, source_generation_manifest_digest,
    verify_source_generation_with_control, ArtifactPage, ArtifactRecord, ArtifactRecordStore,
    BatchReceiptState, CatalogBrowsePage, CatalogBrowseQuery, CatalogEntryType, CatalogPage,
    CatalogRecordStore, CatalogSort, CatalogStreamError, DeletedRecoveryAggregate,
    DeletedRecoveryHashAlgorithm, DeletedRecoveryPage, DeletedRecoveryRecord,
    DeletedRecoveryRecordStore, FacetSummary, FileEntryRecord, NativeWriteInput, NativeWriteReport,
    ParserFieldQuery, ParserPage, ParserRecord, ParserRecordStore, PartitionPage, PartitionRecord,
    PartitionRecordStore, PersistMode, PublishReceipt, ScanDirection, SegmentedReplaceOutcome,
    SourceBuildLayout, SourceCloneProgress, SourceGenerationManifest, SourceGenerationReceipt,
    SourceReadHandle, SourceReadSnapshot, SourceStore, TimelinePage, TimelineParentKind,
    TimelineParentMembership, TimelineProjectionState, TimelineProjectionStatePayload,
    TimelineRecord, TimelineRecordStorageCost, TimelineRecordStore, TimelineStreamError,
    TimelineTypeAfterQuery, VerifiedGenerationClone, WriteBatchReceipt,
};
pub use persistence_fjall::{
    ReadArtifactRecordStore, ReadCatalogRecordStore, ReadDeletedRecoveryRecordStore,
    ReadParserRecordStore, ReadPartitionRecordStore, ReadTimelineRecordStore,
};
pub use recovery::{
    scan_recovery_consistency, RecoveryConsistencyReport, RecoveryIssueRecord, RecoveryScan,
    RecoveryScanRecord, RecoveryState,
};
