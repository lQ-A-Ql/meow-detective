use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::ResourceKind;
use import_core::catalog::validate_published_catalog_result;
use import_core::catalog::CatalogBuildResult;

use super::super::{NamespaceRunError, RuntimeError};

pub fn validate_result(
    result: &CatalogBuildResult,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    cancel: &AtomicBool,
) -> Result<(), RuntimeError> {
    validate_published_catalog_result(result, connection, root, cancel)
        .map_err(super::errors::catalog_error)
}

pub(super) fn namespace_error(error: NamespaceRunError) -> RuntimeError {
    match error {
        NamespaceRunError::LostOwner => RuntimeError::LostOwner,
        NamespaceRunError::Database(error) => RuntimeError::Database(error),
        NamespaceRunError::Storage(error) => RuntimeError::AnalysisStorage(error),
        NamespaceRunError::Io(error) => super::super::proof_state::classify(error),
        NamespaceRunError::Namespace(error) => snapshot_error(error),
        NamespaceRunError::OutputBytes { required, limit } => {
            RuntimeError::resource_limit(ResourceKind::Bytes, required, limit)
        }
        NamespaceRunError::File(super::super::namespace_file_verifier::NamespaceFileVerificationError::UnsupportedSource) => {
            RuntimeError::unsupported(domain::structure::CapabilityKind::FileRange)
        }
        error => RuntimeError::Io(std::io::Error::other(error)),
    }
}

pub(super) fn snapshot_error(
    error: source_kernel::source_runtime::NamespaceSnapshotError,
) -> RuntimeError {
    use source_kernel::source_runtime::NamespaceSnapshotError;
    match error {
        NamespaceSnapshotError::Scope(error) | NamespaceSnapshotError::CheckpointIo(error) => {
            super::super::proof_state::classify(error)
        }
        NamespaceSnapshotError::Database(error) => RuntimeError::Database(error),
        NamespaceSnapshotError::Resource(error) => {
            super::super::proof_state::classify(error.into_io())
        }
        NamespaceSnapshotError::SourceInvalidated => {
            RuntimeError::conflicted(domain::structure::ConflictReason::InputChanged)
        }
        NamespaceSnapshotError::Unsupported(_) => {
            RuntimeError::unsupported(domain::structure::CapabilityKind::Namespace)
        }
        NamespaceSnapshotError::PageBytes { required, limit } => {
            RuntimeError::resource_limit(ResourceKind::Bytes, required, limit)
        }
        NamespaceSnapshotError::PageRows { requested, limit } => RuntimeError::resource_limit(
            ResourceKind::ActiveWork,
            u64::from(requested),
            u64::from(limit),
        ),
        error => RuntimeError::Io(std::io::Error::other(error)),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/native_namespace_errors.rs"]
mod tests;
