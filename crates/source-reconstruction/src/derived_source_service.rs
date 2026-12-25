use std::sync::atomic::AtomicBool;

use domain::{DataSource, DataSourceId};
use thiserror::Error;

mod authorized;
mod catalog_build;
mod catalog_manifest;
mod filesystem;
pub(crate) mod finalizer;
mod materialization;
mod replicas;

pub use authorized::{
    load_rbd_input_for_image, load_rbd_inputs, materialize_rbd_source_from_inputs,
    validate_rbd_registration, AuthorizedRbdInputs, AuthorizedRbdMaterialization,
};
pub use materialization::verify_derived_source_catalog;

#[derive(Debug, Error)]
pub enum DerivedSourceError {
    #[error("Ceph scope has no complete OSD source set")]
    IncompleteScope,
    #[error("Ceph source {data_source_id} has no usable OSD inventory")]
    MissingInventory { data_source_id: String },
    #[error("Ceph source {data_source_id} has conflicting OSD inventory")]
    ConflictingInventory { data_source_id: String },
    #[error("RBD replica coverage is not proven: {state}")]
    ReplicaCoverageNotProven { state: String },
    #[error("RBD reconstruction failed: {0}")]
    Reconstruction(String),
    #[error("RBD image {0} has no supported filesystem")]
    NoFilesystem(String),
    #[error("RBD derived source has an invalid {field}")]
    InvalidIdentity { field: &'static str },
    #[error("RBD derived source processing phase '{phase}' is already running")]
    ProcessingBusy { phase: &'static str },
    #[error("RBD derived source processing was cancelled")]
    ProcessingCancelled,
    #[error("RBD derived source state is inconsistent: {0}")]
    InconsistentState(String),
    #[error(
        "RBD derived source Catalog is incomplete because {diagnostic_count} filesystem entries or directories could not be enumerated reliably ({diagnostic_breakdown})"
    )]
    IncompleteCatalog {
        diagnostic_count: usize,
        diagnostic_breakdown: String,
    },
    #[error("RBD logical volume layout is unsupported: {0}")]
    UnsupportedLvm(String),
    #[error("RBD derived source database failed: {0}")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("RBD derived source I/O failed: {0}")]
    Io(#[from] std::io::Error),
}

pub type DerivedSourceResult<T> = Result<T, DerivedSourceError>;

#[derive(Debug, Clone)]
pub struct MaterializedRbdSource {
    pub data_source: DataSource,
    pub file_count: u64,
    pub directory_count: u64,
    pub total_size: u64,
    pub created_count: u64,
    pub modified_count: u64,
    pub accessed_count: u64,
    pub changed_count: u64,
    pub catalog_digest: String,
}

pub(super) fn derived_data_source_id(
    ceph_scope_id: &str,
    image_id: &str,
) -> DerivedSourceResult<DataSourceId> {
    validate_scope_id(ceph_scope_id)?;
    validate_identity_component("image ID", image_id)?;
    let scope_digest = blake3::derive_key(
        "Meow Detective derived RBD scope ID v1",
        ceph_scope_id.as_bytes(),
    );
    let scope_digest = hex::encode(&scope_digest[..10]);
    Ok(DataSourceId(format!("rbd-{}-{image_id}", scope_digest)))
}

fn validate_scope_id(value: &str) -> DerivedSourceResult<()> {
    if value.is_empty() || value.len() > 160 || value.contains('\0') || value.contains(['/', '\\'])
    {
        Err(DerivedSourceError::InvalidIdentity {
            field: "Ceph scope ID",
        })
    } else {
        Ok(())
    }
}

fn validate_identity_component(field: &'static str, value: &str) -> DerivedSourceResult<()> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(DerivedSourceError::InvalidIdentity { field });
    }
    Ok(())
}

fn ensure_not_cancelled(cancel_token: &AtomicBool) -> DerivedSourceResult<()> {
    if cancel_token.load(std::sync::atomic::Ordering::Relaxed) {
        Err(DerivedSourceError::ProcessingCancelled)
    } else {
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/unit/derived_source_service.rs"]
mod tests;
