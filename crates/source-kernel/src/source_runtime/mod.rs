//! Source-scoped reads, verification, publication leases, and resource admission.

pub(crate) mod host_io_domain;
pub(crate) mod leaf_admission;
pub(crate) mod leaf_cache;
pub(crate) mod leaf_schedule;
pub(crate) mod lease;
pub(crate) mod leased_reader;
pub(crate) mod namespace_snapshot;
pub(crate) mod native_proof;
pub(crate) mod object_version;
pub(crate) mod publication_guard;
pub(crate) mod range_view;
pub(crate) mod read_scope;
pub(crate) mod resources;
pub(crate) mod snapshot_analysis;
pub(crate) mod verification;
pub(crate) mod work_admission;

pub use host_io_domain::identify_host_io_domain;
pub use leaf_admission::{
    global_leaf_admission, LeafAdmission, LeafAdmissionError, LeafAdmissionLimits,
    LeafAdmissionSnapshot, LeafIoPermit,
};
pub use leaf_cache::{
    global_leaf_cache, LeafCache, LeafCacheError, LeafCacheLimits, LeafCacheSnapshot,
    LeafLoadControl, LeafUnitWitness, VerifiedLeafBuffer,
};
pub use leaf_schedule::{
    sweep_leaf_ranges, ClassSnapshot, ConsumerChange, ConsumerTarget, GoalId, GoalSnapshot,
    HostIoDomainId, LeafConsumer, LeafInterval, LeafRangeDemand, LeafReadIdentity, LeafReadKey,
    LeafScheduleError, LeafTicketStatus, LeafWorkRequest, ReadyPoll, ReadyTicket, SchedulerLimits,
    SweepBudget, SweepResult, TicketId, LEAF_QUANTUM_BYTES,
};
pub use lease::{
    invalidate_case, invalidate_source, SourceInvalidated, SourcePublicationFence,
    SourcePublicationLease, SourceReadLease,
};
pub use leased_reader::bind_reader;
pub use namespace_snapshot::{
    FileNamespaceSnapshot, NamespaceCheckpoint, NamespaceSnapshotError, NamespaceSnapshotPage,
    UnsupportedNamespaceFeature, FILE_NAMESPACE_ORDERING_ID, FILE_NAMESPACE_PROJECTION,
    MAX_NAMESPACE_PAGE_BYTES, MAX_NAMESPACE_PAGE_ROWS,
};
pub use native_proof::{
    observation_log as native_observation_log, plan as native_proof_plan, NativeProofReader,
};
pub use object_version::for_revision as object_version_for_revision;
pub use publication_guard::SourcePublicationGuard;
pub use range_view::{check_active, RangeReadError, VerifiedView};
#[cfg(windows)]
pub use read_scope::held_file_observation;
pub use read_scope::{
    binding_for_scope, catalog_generation, physical_file_identity, physical_file_observation,
    require_generation, require_match, BindingError, ScopedEvidenceReader, SourceReadScope,
};
pub use resources::{
    open_e01_plan, BudgetedReader, CaseReaderAdmission, ReaderBudget, ResourceRoute, SharedPlan,
    WorkspaceAdmission,
};
pub use snapshot_analysis::{
    acquire_published_scope, SnapshotAnalysisProof, SnapshotAnalysisSession,
};
pub use verification::{
    ValidatedReceipt, VerificationBatch, VerificationBatchStats, VerificationRequest,
};
pub use work_admission::{global_admission as global_work_admission, WorkAdmission, WorkPermit};
