//! Explicit, source-scoped PNG carving. Ordinary imports never call this use case.
pub(crate) mod access;
mod persistence;
mod query;
mod range;
pub(crate) mod run;
pub use query::search_carved_artifacts;
pub use range::{export_carved_artifact, read_carved_artifact_range};
