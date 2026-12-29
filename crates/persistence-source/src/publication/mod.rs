//! Source build finalize/seal/publish.

mod analysis_gc;
pub(crate) mod build;
pub(crate) mod case_projection;
pub(crate) mod catalog_phase;
pub(crate) mod catalog_publication;
mod gc_scheduler;
pub(crate) mod generation;

pub use case_projection::{
    request_in_transaction as request_case_projection_in_transaction,
    requested as case_projection_requested,
};
pub use catalog_phase::CatalogPhaseAttempt;
pub use catalog_publication::{
    discard_unpublished_catalog_build, ensure_not_cancelled, publish_build,
    recover_prepared_publication, restore_prepared_build, seal_catalog, seal_catalog_generation,
    seal_catalog_generation_with_records, verify_publication, verify_registered_catalog,
    CatalogProjection, StructureBuildRequest, StructurePublicationAttempt,
    StructurePublicationError, StructurePublicationValidator,
};
pub use generation::{
    active_generation_root, publish_generation, GenerationProgress, GenerationPublication,
    GenerationPublicationError,
};

pub use analysis_gc::{
    has_pending_analysis_gc, reclaim_analysis_generations, AnalysisGenerationGcOutcome,
};
#[cfg(feature = "test-fixtures")]
pub use gc_scheduler::drain_analysis_generation_gc;
pub(crate) use gc_scheduler::notify_generation_source_idle;
pub use gc_scheduler::request_analysis_generation_gc;

pub use build::{
    discard_source_build_db, finalize_source_build_db, open_fresh_source_build_db,
    preserve_unpublished_source_build_db, publish_source_build_db, source_build_db_path,
    verify_finalized_source_db, SOURCE_BUILD_WAL_AUTOCHECKPOINT_PAGES,
};
