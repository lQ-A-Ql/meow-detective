//! Native catalog construction shared by import jobs and structure activities.

mod build;
mod completion;
mod diagnostics;
mod execution;
mod failure;
mod finalization;
mod input;
mod local_lvm;
mod observation;
mod platform;
mod publication_error;
mod published;
mod result;

use std::{path::Path, sync::atomic::AtomicBool, sync::Arc};

use domain::structure::{AcquisitionId, SourceCaptureRef};

use crate::import_precheck::ImportSourceConfig;

pub use crate::import_pipeline::{
    cache_statuses_from_profile, format_partition_progress_detail,
    format_partition_record_root_name, format_partition_root_name,
    import_phase_progress_from_profile, job_cancellation_dto, partial_results_from_profile,
    source_import_operation_id, ImportEventSink, ImportProfileOutputError, ImportProfiler,
    NoopImportEventSink,
};
pub use crate::import_scheduler::{
    global_import_activity, resolve_import_worker_count, ImportActivity, ImportActivitySnapshot,
};
pub use crate::parallel_enum::ParallelEnumError;
pub use crate::staging::StagingError;
pub(crate) use build::build_catalog;
pub use diagnostics::CatalogDiagnosticLocator;
pub use execution::build_native_catalog;
pub use failure::record_catalog_failure_in_transaction;
pub(crate) use local_lvm::SourceLocalLvmFactory;
pub use publication_error::CatalogPublicationError;
pub use published::{
    published_catalog_result, recover_catalog_handoffs, validate_published_catalog_result,
};
pub use result::{
    published_namespace_locator, CatalogBuildResult, CatalogContent, CatalogCounts, CatalogHandoff,
    CatalogNamespaceLocator, CatalogPublication,
};

/// A captured input is consumed without rebinding its revision. Observations
/// retain the native source's consistency limits and do not claim a byte digest.
#[derive(Debug, Clone)]
pub enum CatalogInputPolicy {
    Frozen(SourceCaptureRef),
    Observe(AcquisitionId),
}

pub type CatalogPublicationGuard<'a> =
    dyn Fn(&rusqlite::Connection) -> Result<(), CatalogPublicationError> + 'a;

pub struct NativeCatalogRequest<'a> {
    pub connection: &'a rusqlite::Connection,
    pub case_id: &'a domain::CaseId,
    pub case_root: &'a Path,
    pub source: &'a domain::DataSource,
    pub job_id: &'a domain::JobId,
    pub import_config: ImportSourceConfig,
    pub input_policy: CatalogInputPolicy,
    pub cancel: &'a Arc<AtomicBool>,
    pub deadline_unix_ms: Option<u64>,
    pub max_workers: Option<usize>,
    pub event_sink: Option<&'a dyn ImportEventSink>,
    pub profiler: Option<&'a ImportProfiler>,
    pub validate_publication: Option<&'a CatalogPublicationGuard<'a>>,
}

#[derive(Debug, thiserror::Error)]
pub enum NativeCatalogError {
    #[error("catalog construction requires an autocommit case connection")]
    ActiveCaseTransaction,
    #[error("catalog input differs from the registered source")]
    SourceIdentity,
    #[error("catalog acquisition differs from the authorized input")]
    AcquisitionIdentity,
    #[error("this native source requires an explicit observation policy")]
    ObservationRequired,
    #[error("this derived source has its own native catalog builder")]
    DerivedSource,
    #[error("a published catalog requires a separately authorized generation to be rebuilt")]
    PublishedCatalogImmutable,
    #[error("the published catalog has no complete native build result")]
    CatalogResultUnavailable,
    #[error("the published catalog result differs from its native publication")]
    CatalogResultChanged,
    #[error("catalog construction was cancelled")]
    Cancelled,
    #[error("catalog source binding changed")]
    SourceChanged,
    #[error("catalog source database connection is missing")]
    SourceConnectionMissing,
    #[error("catalog source runtime is missing")]
    SourceRuntimeMissing,
    #[error("catalog collection plan is missing")]
    CollectionPlanMissing,
    #[error("catalog collection member identity is missing")]
    CollectionMemberMissing,
    #[error("catalog source import operation is missing")]
    SourceOperationMissing,
    #[error("catalog source operation identity differs")]
    SourceOperationMismatch,
    #[error("catalog source generation is missing")]
    GenerationMissing,
    #[error("catalog source generation is still in use")]
    GenerationInUse,
    #[error("catalog publication path differs from its generation")]
    PublicationPathMismatch,
    #[error("catalog source has no supported filesystem partitions")]
    NoSupportedPartitions,
    #[error("catalog partitions could not be enumerated")]
    NoEnumerablePartitions,
    #[error("catalog source kind requires another builder")]
    UnsupportedSourceKind,
    #[error("catalog probe differs from retained staging work")]
    ProbeChanged,
    #[error("catalog CephFS namespace locator is invalid")]
    InvalidNamespaceLocator,
    #[error("catalog was published before a subsequent operation failed: {0}")]
    Published(#[source] Box<NativeCatalogError>),
    #[error(transparent)]
    File(#[from] evidence_access::file_service::FileServiceError),
    #[error("catalog resource reservation failed: {0}")]
    Resource(#[from] source_kernel::resource_budget::ResourceError),
    #[error(transparent)]
    Staging(#[from] crate::staging::StagingError),
    #[error(transparent)]
    Partition(#[from] crate::import_pipeline::partition::PartitionBuildError),
    #[error(transparent)]
    ParallelEnumeration(#[from] crate::parallel_enum::ParallelEnumError),
    #[error(transparent)]
    Collection(#[from] evidence_access::datasource_service::CollectionPlanError),
    #[error(transparent)]
    Probe(#[from] evidence_access::datasource_service::DataSourceError),
    #[error(transparent)]
    Content(#[from] evidence_access::source_runtime::content::ContentError),
    #[error(transparent)]
    Projection(#[from] evidence_access::catalog_projection::CatalogProjectionError),
    #[error(transparent)]
    PartitionStorage(#[from] evidence_access::partition_storage_service::PartitionStorageError),
    #[error(transparent)]
    Fjall(#[from] persistence_source::fjall::FjallStorageError),
    #[error(transparent)]
    Access(#[from] evidence_access::structure_access::TargetAccessError),
    #[error(transparent)]
    ByteRange(#[from] domain::structure::ByteRangeError),
    #[error(transparent)]
    Sparse(#[from] image_android::SparseImageError),
    #[error(transparent)]
    Ceph(#[from] ceph_reconstruction::import_pipeline::CephMetadataError),
    #[error(transparent)]
    Publication(#[from] CatalogPublicationError),
    #[error(transparent)]
    ProcessingPublication(#[from] crate::native_processing_service::ProcessingPublicationError),
    #[error(transparent)]
    Observation(#[from] evidence_access::structure_observation::StructureObservationError),
    #[error(transparent)]
    Profile(#[from] crate::import_pipeline::ImportProfileOutputError),
    #[error(transparent)]
    Platform(#[from] domain::DataSourcePlatformParseError),
    #[error(transparent)]
    Outcome(#[from] domain::structure::OutcomeError),
    #[error("catalog execution failed: {0:?}")]
    TargetFailure(domain::structure::TargetFailure),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error("catalog input access failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("catalog source storage failed: {0}")]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),
    #[error("catalog namespace could not be opened: {0}")]
    Namespace(#[from] source_kernel::source_runtime::namespace_snapshot::NamespaceSnapshotError),
    #[error("catalog diagnostics could not be saved: {0}")]
    Artifact(#[from] artifact_storage::ArtifactStorageError),
    #[error("catalog publication result is invalid: {0}")]
    ResultEncoding(#[from] serde_json::Error),
}

impl From<rusqlite::Error> for NativeCatalogError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.into())
    }
}

mod error_category;
