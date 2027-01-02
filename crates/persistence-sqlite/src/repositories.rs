//! app.db / case-graph.sqlite repositories.
//!
//! Source-scoped detail repositories live in `persistence-source`::
//! `repositories`; this crate keeps the case database, case graph, and generic
//! SQLite utilities.

mod analysis;
mod case;
mod lineage;
mod structure;
mod topology;

pub(crate) use analysis::*;
pub(crate) use case::*;
pub(crate) use lineage::*;
pub(crate) use structure::*;
pub(crate) use topology::*;

pub use audit_repo::{AuditAction, AuditLogEntry, AuditRepo};
pub use batch_repo::{BatchJobStatusCounts, BatchRepo};
pub use bitlocker_restore_intent_repo::{
    BitLockerRestoreIntent, BitLockerRestoreIntentRepo, BitLockerRestoreStatus,
};
pub use case_graph_repo::{CaseGraphProjection, CaseGraphRepo};
pub use case_repo::{CaseMetrics, CaseRepo};
pub use catalog_publication_repo::{seal_for, CatalogPublication, CatalogPublicationRepo};
pub use ceph_fs_lineage_repo::{
    cephfs_lineage_fingerprint, insert_cephfs_lineage_in_transaction,
    CephFsDerivedLineageAggregate, CephFsDerivedLineageRecord, CephFsDerivedLineageRepo,
    CephFsDerivedMapProvenanceRecord, CephFsDerivedPoolRecord, CephFsDerivedPoolSourceRecord,
};
pub use ceph_rbd_lineage_repo::{
    insert_aggregate_in_transaction, validate_aggregate, CephRbdLineageAggregate,
    CephRbdLineageRecord, CephRbdLineageRepo, CephRbdReplicaRecord,
};
pub use content_index_repo::{ContentIndexCheckpoint, ContentIndexRepo};
pub use datasource_repo::{DataSourceRepo, DataSourceStorage};
pub use environment_object_repo::{EnvironmentObjectRecord, EnvironmentObjectRepo};
pub use evidence_digest_repo::{
    CapturedEvidenceDigest, EvidenceDigestRecord, EvidenceDigestRepo, FileSha256Record,
};
pub use evidence_lineage_repo::archive::{
    install_reader as install_lineage_archive_reader, ArchiveCommitProof, ArchiveRead,
    ArchiveRecordVerification, ArchiveRegistrationInput, ArchiveRegistrationPreparation,
    ArchiveSeal, ArchiveSubjectLookup, ArchiveWorkRunner, ArchivedOutputAssertion,
    ArchivedSubjectInspect, HistoricalAssertion, HistoricalAssertionLookup,
    HistoricalFileReference, HistoricalReferenceKeys, HistoricalReferenceLookup,
    Index as LineageArchiveIndex, IndexedRecord as LineageArchiveIndexedRecord,
    NativeRecord as LineageArchiveRecord, PreparedArchiveLookup, PreparedArchiveRegistration,
    Registration as LineageArchiveRegistration, SerialArchiveWorkRunner, VerifiedArchive,
    VerifiedArchiveRecords,
};
pub use evidence_lineage_repo::{
    AdjacencyQuery, AnalysisRecordSetVerifier, AssertionHeadChange, AssertionPublication,
    AssertionPublicationResult, AssertionVersionRecord, EvidenceLineageRepo, EvidenceSupportLink,
    ExecutionBinding, HeadExpectation, LineagePage, LineagePageCursor, LineagePageRequest,
    LineageRepoError, LineageRepoResult, PreparedProjectionBatch, PreparedProjectionItem,
    PreparedSnapshotPage, ProjectionClaim, ProjectionExecutionAuthority, ProjectionExecutionCache,
    ProjectionIntent, ProjectionPageCommit, ProjectionProgress, ProjectionRequest,
    ProjectionSession, ProjectionState, ReportArchiveProof, ReportPublication, ReportSourceBinding,
    SealedLineageCursor, SealedLineageFact, SealedLineagePage, SnapshotExecutionEvidence,
    SnapshotProjectionEvidence, SnapshotProjectionPage, VerifiedLineagePage,
    MAX_LINEAGE_PAGE_BYTES, MAX_LINEAGE_PAGE_ROWS, MAX_LINEAGE_RECORD_BYTES,
    NATIVE_EXECUTION_PROJECTION, NATIVE_INVESTIGATION_PROJECTION,
};
pub use evidence_task_repo::{EvidenceTaskRecord, EvidenceTaskRepo};
pub use external_evidence_repo::ExternalEvidenceRepo;
pub use fingerprint_repo::ForensicFingerprintRepo;
pub use graph_repo::{
    Direction, FileTreeProjectionPage, FileTreeProjectionRecord, GraphNeighborPage,
    GraphNeighborQuery, GraphNodePageCursor, GraphRepo, GraphSnapshot, GraphStorageOps,
};
pub use import_batch_repo::{ImportBatchMemberRecord, ImportBatchRecord, ImportBatchRepo};
pub use infrastructure_graph_repo::{
    InfrastructureGraphEdgeRecord, InfrastructureGraphNodeRecord, InfrastructureGraphRepo,
};
pub use infrastructure_network_fact_repo::{
    InfrastructureNetworkFactRecord, InfrastructureNetworkFactRepo,
};
#[cfg(feature = "test-fixtures")]
pub use investigation_step_repo::StepFilters;
pub use investigation_step_repo::{InvestigationStep, InvestigationStepRepo};
pub use job_repo::{JobRepo, JobSummaryRow};
pub use ledger_repo::{LedgerEntry, LedgerEventInput, LedgerRepo, LedgerVerification};
pub use mcp_task_binding_repo::{JobAdmissionRow, McpTaskBinding, McpTaskBindingRepo};
pub use nested_evidence_repo::{NestedEvidenceDerivedRow, NestedEvidenceRepo, NestedRangeLocator};
pub use processing_phase_repo::{
    DataSourceProcessingPhaseRecord, DataSourceProcessingPhaseRepo, ProcessingPhase,
    ProcessingPhaseClaim, ProcessingPhaseCompletion, ProcessingPhaseState,
    ProcessingPhaseTransition,
};
pub use report_repo::{ReportRecord, ReportRepo};
pub use source_capability_repo::{SourceCapabilityRepo, SourceCapabilityRow};
pub use source_revision_repo::{DataSourceRevisionParentRow, SourceRevisionRepo};
pub use storage_control_repo::{
    ArtifactObjectRecord, ArtifactReferenceRecord, StorageControlRepo, StorageManifestRecord,
    StorageOperationRecord, StorageOperationState, StorageRepairEventRecord,
};
pub use storage_object_repo::{LvmMember, StorageObjectRecord, StorageObjectRepo};
pub use storage_recovery_repo::StorageRecoveryStatusRecord;
pub use structure_activity_repo::{ActivityRecord, StructureActivityRepo};
pub use structure_intake_repo::{
    StructureIntakeError, StructureIntakeRecord, StructureIntakeRepo, StructureIntakeState,
};
pub use structure_lifecycle_repo::{
    AttemptOutcome, AttemptPublication, EvidenceTaskBinding, FollowupProjection, ManifestHandoff,
    RequestBinding, SourceCatalogHandoff, StructureLifecycleRepo,
};
pub use structure_namespace_checkpoint_repo::{
    NamespaceCheckpointRecord, NamespacePageCommit, StructureNamespaceCheckpointRepo,
};
pub use structure_observation_repo::{ObservationState, StructureObservationRepo};
pub use structure_receipt_repo::{
    StoredStructureReceipt, StructureReceiptCursor, StructureReceiptError, StructureReceiptPage,
    StructureReceiptPageRequest, StructureReceiptRepo, StructureReceiptResult,
    StructureReceiptRunCursor, StructureReceiptRunPage, StructureReceiptRunPageRequest,
    StructureReceiptScope, MAX_STRUCTURE_RECEIPT_BYTES, MAX_STRUCTURE_RECEIPT_PAGE_BYTES,
    MAX_STRUCTURE_RECEIPT_PAGE_ROWS,
};
pub use structure_run_control_repo::{
    RunAttemptSelection, RunControlError, RunControlResult, RunControlRetry, RunControlScope,
    RunControlSnapshot, RunRetryIntent, StructureRunControlRepo, UnstartedCancellationSettlement,
    MAX_CONTROL_BYTES, MAX_CONTROL_TARGETS,
};
pub use structure_run_input_repo::{
    RunInputCursor, RunInputPage, RunInputPageRequest, RunInputRecord, RunInputSourceReceipt,
    RunInputStatistics, StructureRunInputError, StructureRunInputRepo, StructureRunInputResult,
    MAX_RUN_INPUT_BYTES, MAX_RUN_INPUT_PAGE_BYTES, MAX_RUN_INPUT_PAGE_ROWS,
};
pub use structure_run_repo::{
    ActivityLineageState, RunActivity, RunActivityRegistration, RunActivityUpdate,
    RunAttemptRecord, RunBindingProgress, RunCapabilityProducer, RunCheckpoint, RunCreation,
    RunEvent, RunEventRecord, RunPage, RunPageCursor, RunPageRequest, RunRecord, RunRegistration,
    RunRepoError, RunRepoResult, StructureRunRepo, MAX_DEPENDENCIES, MAX_RECORD_BYTES,
    MAX_REGISTRATION_BATCH, MAX_REGISTRATION_BYTES, MAX_REGISTRATION_DEPENDENCIES,
};
pub use structure_view_attempt_repo::StructureViewAttemptRepo;
pub use topology_artifact_repo::{TopologyArtifactRecord, TopologyArtifactRepo};
pub use topology_edge_repo::{TopologyEdgeRecord, TopologyEdgeRepo};
pub use topology_membership_repo::{TopologyMembershipRecord, TopologyMembershipRepo};
pub use topology_projection_repo::TopologyProjectionRepo;
pub use topology_scope_repo::{
    TopologyScopeMembership, TopologyScopeRecord, TopologyScopeRepo, TopologyScopeSummary,
};
