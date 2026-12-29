//! app.db / case-graph.sqlite repositories.
//!
//! Source-scoped detail repositories live in `persistence-source`::
//! `repositories`; this crate keeps the case database, case graph, and generic
//! SQLite utilities.

pub(crate) mod audit_repo;
pub(crate) mod batch_repo;
pub(crate) mod bitlocker_restore_intent_repo;
pub(crate) mod case_graph_repo;
pub(crate) mod case_repo;
pub(crate) mod catalog_publication_repo;
pub(crate) mod ceph_fs_lineage_repo;
pub(crate) mod ceph_rbd_lineage_repo;
pub(crate) mod content_index_repo;
pub(crate) mod datasource_repo;
pub(crate) mod entity_repo;
pub(crate) mod environment_object_repo;
pub(crate) mod evidence_digest_repo;
pub(crate) mod evidence_lineage_repo;
pub(crate) mod evidence_task_repo;
pub(crate) mod fingerprint_repo;
pub(crate) mod graph_repo;
pub(crate) mod infrastructure_graph_repo;
pub(crate) mod infrastructure_network_fact_repo;
pub(crate) mod investigation_step_repo;
pub(crate) mod job_repo;
pub(crate) mod ledger_repo;
pub(crate) mod linux_import_set_repo;
pub(crate) mod linux_topology_artifact_repo;
pub(crate) mod linux_topology_edge_repo;
pub(crate) mod linux_topology_membership_repo;
pub(crate) mod linux_topology_scope_repo;
pub(crate) mod mcp_task_binding_repo;
pub(crate) mod nested_evidence_repo;
pub(crate) mod processing_phase_repo;
pub(crate) mod report_repo;
pub(crate) mod source_capability_repo;
pub(crate) mod source_revision_repo;
pub(crate) mod storage_control_repo;
pub(crate) mod storage_object_repo;
pub(crate) mod storage_recovery_repo;
pub(crate) mod structure_activity_repo;
pub(crate) mod structure_intake_repo;
pub(crate) mod structure_lifecycle_repo;
pub(crate) mod structure_namespace_checkpoint_repo;
pub(crate) mod structure_observation_repo;
pub(crate) mod structure_receipt_repo;
pub(crate) mod structure_run_control_repo;
pub(crate) mod structure_run_input_repo;
pub(crate) mod structure_run_repo;
pub(crate) mod structure_view_attempt_repo;
pub(crate) mod topology_projection_repo;

pub(crate) mod linux_cluster_query_repo;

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
pub use entity_repo::{
    delete_entity_nodes, delete_graph_node, find_entity_index_row, get_entity_index_row,
    insert_merge_log, query_entity_nodes, relationship_candidates, repoint_incoming_edges,
    repoint_outgoing_edges, upsert_entity_index, upsert_entity_relationship,
    upsert_resolved_entity, RelationshipCandidate, RelationshipPattern,
};
pub use environment_object_repo::{EnvironmentObjectRecord, EnvironmentObjectRepo};
pub use evidence_digest_repo::{
    CapturedEvidenceDigest, EvidenceDigestRecord, EvidenceDigestRepo, FileSha256Record,
};
pub use evidence_lineage_repo::archive::{
    install_reader as install_lineage_archive_reader, ArchiveRead, ArchiveRegistrationInput,
    ArchiveSeal, ArchivedOutputAssertion, ArchivedSubjectInspect, HistoricalAssertion,
    HistoricalAssertionLookup, HistoricalFileReference, HistoricalRecordLookup,
    HistoricalReferenceKeys, HistoricalReferenceLookup, Index as LineageArchiveIndex,
    IndexedRecord as LineageArchiveIndexedRecord, NativeRecord as LineageArchiveRecord,
    PreparedArchiveLookup, PreparedArchiveRegistration, Registration as LineageArchiveRegistration,
    VerifiedArchiveRecords,
};
pub use evidence_lineage_repo::{
    AdjacencyQuery, AnalysisRecordSetVerifier, AssertionHeadChange, AssertionPublication,
    AssertionPublicationResult, AssertionVersionRecord, EvidenceLineageRepo, EvidenceSupportLink,
    ExecutionBinding, HeadExpectation, LineagePage, LineagePageCursor, LineagePageRequest,
    LineageRepoError, LineageRepoResult, PreparedProjectionBatch, PreparedProjectionItem,
    ProjectionClaim, ProjectionExecutionAuthority, ProjectionExecutionCache, ProjectionIntent,
    ProjectionPageCommit, ProjectionProgress, ProjectionRequest, ProjectionSession,
    ProjectionState, ReportArchiveProof, ReportPublication, ReportSourceBinding,
    SealedLineageCursor, SealedLineageFact, SealedLineagePage, SnapshotExecutionEvidence,
    SnapshotProjectionEvidence, SnapshotProjectionPage, VerifiedLineagePage,
    MAX_LINEAGE_PAGE_BYTES, MAX_LINEAGE_PAGE_ROWS, MAX_LINEAGE_RECORD_BYTES,
    NATIVE_EXECUTION_PROJECTION, NATIVE_INVESTIGATION_PROJECTION,
};
pub use evidence_task_repo::{EvidenceTaskRecord, EvidenceTaskRepo};
pub use fingerprint_repo::ForensicFingerprintRepo;
pub use graph_repo::{
    Direction, FileTreeProjectionPage, FileTreeProjectionRecord, GraphNeighborPage,
    GraphNeighborQuery, GraphNodePageCursor, GraphRepo, GraphSnapshot,
};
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
pub use linux_cluster_query_repo::{LinuxClusterQueryRepo, LinuxImportSetSummaryRecord};
pub use linux_import_set_repo::{
    LinuxImportSetMemberRecord, LinuxImportSetRecord, LinuxImportSetRepo,
};
pub use linux_topology_artifact_repo::{LinuxTopologyArtifactRecord, LinuxTopologyArtifactRepo};
pub use linux_topology_edge_repo::{LinuxTopologyEdgeRecord, LinuxTopologyEdgeRepo};
pub use linux_topology_membership_repo::{
    LinuxTopologyMembershipRecord, LinuxTopologyMembershipRepo,
};
pub use linux_topology_scope_repo::{
    LinuxTopologyScopeMembership, LinuxTopologyScopeRecord, LinuxTopologyScopeRepo,
    LinuxTopologyScopeSummary,
};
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
pub use storage_object_repo::{StorageObjectRecord, StorageObjectRepo};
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
pub use topology_projection_repo::TopologyProjectionRepo;
