//! Source runtime factories and identity helpers.
//!
//! Publication leases and resource accounting live in
//! `source-kernel::source_runtime`; this module owns the reader factory and the
//! per-source runtime identities built on top of it.

pub(crate) mod collection_input;
pub(crate) mod composite_resources;
pub(crate) mod content;
pub(crate) mod factory;
pub(crate) mod identity;
pub(crate) mod media;
pub(crate) mod nested_range;
pub(crate) mod snapshot;

pub use crate::ceph::{
    build_derived_rbd_runtime, build_derived_rbd_runtime_bound, DerivedRbdRuntime,
};
pub use collection_input::{
    CollectionInput, MappedCollectionInput, MappedReads, NativeCollectionMapping,
};
pub use content::{
    acquire_catalog_scope, capture as capture_source_content,
    capture_factory as capture_source_content_factory, load_registered_content,
    persist_registered_content, ContentError, SnapshotFactory, SourceContent,
};
pub use factory::{
    open_factory, open_factory_for_case, open_factory_in_pool, open_factory_with_cancel,
    open_reader_for_case,
};
pub use identity::{SourceIdentity, SourceRuntime};
pub use image_access::e01_plan::SharedPlan as E01AnalysisPlan;
pub use image_access::e01_reader_cache::acquire_analysis_plan as acquire_e01_analysis_plan;
pub use media::{
    catalog_scope as media_catalog_scope, media_source_scope,
    open_for_scope as open_media_for_scope, SourceMediaError,
};
pub use nested_range::NestedRangeFactory;
pub use snapshot::SourceSnapshot;
pub(crate) use source_kernel::source_runtime as lease;
pub(crate) use source_kernel::source_runtime as resources;
pub(crate) use source_kernel::source_runtime::invalidate_case;
pub(crate) use source_kernel::source_runtime::invalidate_source;
pub(crate) use source_kernel::source_runtime::SourceInvalidated;
