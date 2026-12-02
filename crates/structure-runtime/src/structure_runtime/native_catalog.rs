//! Native source catalog activities and capabilities backed by published snapshots.

mod capability;
mod definition;
mod errors;
mod execute;
mod namespace;
mod namespace_definition;
mod namespace_execution;
mod namespace_file_receipts;
mod namespace_operation;
mod namespace_pages;
mod namespace_result;
mod namespace_storage;
mod operation;
mod prepared_input;
mod published_execution;
mod published_operation;
mod published_query;
mod published_result;
mod published_seed;
mod validation;

use domain::{structure::SourceCaptureRef, JobId};
use import_core::import_pipeline::{ImportEventSink, ImportProfiler};
use import_core::import_precheck::ImportSourceConfig;
use std::sync::Arc;

use super::{ExecutableRegistry, RuntimeError};

pub use capability::{
    catalog_namespace_seed, catalog_namespace_target, published_namespace_seed,
    validate_capabilities, validate_capability,
};
pub(super) use capability::{namespace_seed, published_namespace_target};
pub use definition::native_catalog_activity;
pub use namespace::{open_catalog_namespace_run, run_catalog_namespace, CatalogNamespaceReport};
pub use namespace_pages::{NativeNamespacePage, NativeNamespacePages};
pub use namespace_result::NativeNamespaceResult;
pub use published_result::{PublishedCatalogPublication, PublishedCatalogResult};
pub use published_seed::published_source_seed;
pub use validation::validate_result;

pub const NATIVE_CATALOG_ADAPTER: &str = "native-catalog";
pub const NATIVE_CATALOG_VERSION: &str = "native-catalog/1";
pub const NATIVE_CATALOG_OPERATION: &str = "build-source-catalog";
pub const NATIVE_CATALOG_SOURCE_ROLE: &str = "native-filesystem-candidate";
pub const NATIVE_CATALOG_NAMESPACE_ROLE: &str = "native-catalog-namespace";
pub const NATIVE_PUBLISHED_SOURCE_ROLE: &str = "native-published-source";

#[derive(Debug, Clone)]
pub struct NativeCatalogInput {
    pub capture: SourceCaptureRef,
    pub import_config: ImportSourceConfig,
    pub job_id: JobId,
    pub max_import_workers: Option<u32>,
}

pub fn register_native_catalog(
    registry: &mut ExecutableRegistry,
    inputs: Vec<NativeCatalogInput>,
    import_events: Option<Arc<dyn ImportEventSink + Send>>,
    profiler: Option<ImportProfiler>,
) -> Result<(), RuntimeError> {
    let inputs = operation::index_inputs(inputs)?;
    for kind in [
        domain::structure::CapabilityKind::AcquiredBytes,
        domain::structure::CapabilityKind::BlockRange,
        domain::structure::CapabilityKind::Namespace,
    ] {
        registry.register(Box::new(operation::NativeCatalogOperation::new(
            inputs.clone(),
            kind,
            NATIVE_CATALOG_SOURCE_ROLE,
            import_events.clone(),
            profiler.clone(),
        )))?;
    }
    for kind in [
        domain::structure::CapabilityKind::AcquiredBytes,
        domain::structure::CapabilityKind::BlockRange,
    ] {
        registry.register(Box::new(operation::NativeCatalogOperation::new(
            inputs.clone(),
            kind,
            super::native_discovery::BLUESTORE_CANDIDATE_ROLE,
            import_events.clone(),
            profiler.clone(),
        )))?;
    }
    register_published_catalog(registry)
}

pub fn register_published_catalog(registry: &mut ExecutableRegistry) -> Result<(), RuntimeError> {
    for kind in [
        domain::structure::CapabilityKind::AcquiredBytes,
        domain::structure::CapabilityKind::BlockRange,
        domain::structure::CapabilityKind::Namespace,
    ] {
        registry.register(Box::new(published_operation::PublishedCatalogOperation {
            kind,
        }))?;
    }
    registry.register(Box::new(namespace_operation::NamespaceOperation))
}
