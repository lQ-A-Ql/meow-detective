//! Engine-agnostic source detail storage facade.
//!
//! Business crates consume typed record stores, read snapshots, generation lifecycle helpers,
//! metadata facades, and recovery scans through this module without depending on raw keyspace,
//! key-encoding, or envelope mechanics.

pub mod analysis_baseline;
mod durability;
pub mod generation;
pub mod meta;
pub mod meta_records;
pub mod recovery;
pub mod test_fixtures;

pub use durability::WriteDurability;
pub use persistence_fjall::instrumentation;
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
