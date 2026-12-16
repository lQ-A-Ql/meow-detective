//! Source runtime factories and identity helpers.
//!
//! Publication leases and resource accounting live in
//! `source-kernel::source_runtime`; this module owns the reader factory and the
//! per-source runtime identities built on top of it.

pub mod collection_input;
pub(crate) mod composite_resources;
pub mod content;
pub mod factory;
pub mod identity;
pub mod media;
pub mod nested_range;
pub mod partition;
pub mod snapshot;

pub use factory::{open_factory, open_factory_for_case, open_factory_with_cancel};
pub use identity::{SourceIdentity, SourceRuntime};
pub use partition::PartitionReadPlan;
pub(crate) use source_kernel::source_runtime as lease;
pub(crate) use source_kernel::source_runtime as resources;
pub(crate) use source_kernel::source_runtime::invalidate_case;
pub(crate) use source_kernel::source_runtime::invalidate_source;
pub(crate) use source_kernel::source_runtime::SourceInvalidated;
