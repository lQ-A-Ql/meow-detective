//! Publication of verified read-only storage views.

mod btrfs_materialization;
mod lvm_materialization;
mod mdraid_materialization;
mod publication_guard;
mod registration;

pub use btrfs_materialization::materialize_btrfs_pool_with_guard;
#[cfg(feature = "test-fixtures")]
pub use lvm_materialization::materialize_lvm_source_catalog;
pub use lvm_materialization::materialize_lvm_volume_with_guard;
pub use mdraid_materialization::materialize_mdraid_array_with_guard;
#[cfg(feature = "test-fixtures")]
pub use mdraid_materialization::{
    materialize_mdraid_source_catalog, materialize_mdraid_source_catalog_with_cancel,
};
pub use publication_guard::PublicationGuard;
