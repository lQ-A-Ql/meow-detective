mod collection;
mod collection_access;
mod collection_content;
mod collection_frozen;
mod collection_groups;
mod collection_memory;
mod collection_observations;
mod collection_verification;
mod diagnostics;
mod discovery;
mod expansion;
mod mdraid;
mod model;
mod pool_access;
pub(super) mod source_identity;
mod unsupported;

pub use collection::{CollectionPlanError, ImageCollectionCatalogSnapshot, ImageCollectionPlan};
pub use collection_frozen::{
    FrozenCollectionSource, NativeCollectionProbe, ProbedCollectionSource,
};
pub use expansion::expand_lvm_pool_candidates;
pub use source_identity::{lvm_source_fingerprint, normalize_lvm_uuid_for_match};
