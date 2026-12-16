//! Native, prepared-source and BitLocker catalog capabilities.

pub use crate::bitlocker_catalog_service::{
    build_unlocked_catalog, current_bitlocker_catalog, published_bitlocker_catalog,
    validate_bitlocker_catalog, BitLockerCatalogError, BitLockerCatalogIdentity,
    BitLockerCatalogPublication, BitLockerCatalogRequest, BitLockerCatalogResult,
    BitLockerCatalogSelection,
};
pub use crate::catalog_build::build_and_publish;
pub use crate::catalog_build::enumerate_block_catalog;
pub use crate::catalog_build::enumerate_catalog;
pub use crate::catalog_build::enumerate_partition;
pub use crate::catalog_build::CatalogRequest;
pub use crate::native_catalog_service::{
    build_native_catalog, cache_statuses_from_profile, format_partition_progress_detail,
    format_partition_record_root_name, format_partition_root_name, global_import_activity,
    import_phase_progress_from_profile, job_cancellation_dto, partial_results_from_profile,
    published_catalog_result, published_namespace_locator, record_catalog_failure_in_transaction,
    recover_catalog_handoffs, resolve_import_worker_count, source_import_operation_id,
    validate_published_catalog_result, CatalogBuildResult, CatalogContent, CatalogCounts,
    CatalogDiagnosticLocator, CatalogHandoff, CatalogInputPolicy, CatalogNamespaceLocator,
    CatalogPublication, CatalogPublicationError, CatalogPublicationGuard, ImportActivity,
    ImportActivitySnapshot, ImportEventSink, ImportProfileOutputError, ImportProfiler,
    NativeCatalogError, NativeCatalogRequest, NoopImportEventSink, ParallelEnumError, StagingError,
};
pub use evidence_access::file_service::FilesystemFactory;
