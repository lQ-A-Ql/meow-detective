//! Native catalog construction shared by import jobs and structure activities.

mod build;
mod diagnostics;
mod execution;
mod input;
mod local_lvm;
mod observation;
mod result;

use std::{path::Path, sync::atomic::AtomicBool, sync::Arc};

use domain::structure::{AcquisitionId, SourceCaptureRef};
use transport::CommandError;

use crate::{import_pipeline::ImportEventSink, import_precheck::ImportSourceConfig};

pub(crate) use build::build_catalog;
pub use diagnostics::CatalogDiagnosticLocator;
pub use execution::build_native_catalog;
pub(crate) use local_lvm::SourceLocalLvmFactory;
pub use result::{
    CatalogBuildResult, CatalogContent, CatalogCounts, CatalogNamespaceLocator, CatalogPublication,
};

/// A captured input is consumed without rebinding its revision. Observations
/// retain the native source's consistency limits and do not claim a byte digest.
#[derive(Debug, Clone)]
pub enum CatalogInputPolicy {
    Frozen(SourceCaptureRef),
    Observe(AcquisitionId),
}

pub struct NativeCatalogRequest<'a> {
    pub connection: &'a rusqlite::Connection,
    pub case_id: &'a domain::CaseId,
    pub case_root: &'a Path,
    pub source: &'a domain::DataSource,
    pub job_id: &'a domain::JobId,
    pub import_config: ImportSourceConfig,
    pub input_policy: CatalogInputPolicy,
    pub cancel: &'a Arc<AtomicBool>,
    pub max_workers: Option<usize>,
    pub event_sink: Option<&'a dyn ImportEventSink>,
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
    #[error("{0}")]
    Operation(CommandError),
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
}

impl From<CommandError> for NativeCatalogError {
    fn from(error: CommandError) -> Self {
        Self::Operation(error)
    }
}
