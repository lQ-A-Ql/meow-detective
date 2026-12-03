use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::{ResourceKind, TargetFailure};
use import_core::native_catalog_service::{validate_published_catalog_result, CatalogBuildResult};

use super::super::{NamespaceRunError, RuntimeError};

pub fn validate_result(
    result: &CatalogBuildResult,
    connection: &rusqlite::Connection,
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
            RuntimeError::Target(TargetFailure::ResourceLimit {
                resource: ResourceKind::Bytes,
                required,
                limit,
            })
        }
        NamespaceRunError::File(super::super::namespace_file_verifier::NamespaceFileVerificationError::UnsupportedSource) => {
            RuntimeError::Target(domain::structure::TargetFailure::UnsupportedFeature {
                capability: domain::structure::CapabilityKind::FileRange,
            })
        }
        error => RuntimeError::Io(std::io::Error::other(error)),
    }
}

pub(super) fn snapshot_error(
    error: source_kernel::source_runtime::namespace_snapshot::NamespaceSnapshotError,
) -> RuntimeError {
    use source_kernel::source_runtime::namespace_snapshot::NamespaceSnapshotError;
    match error {
        NamespaceSnapshotError::Scope(error) | NamespaceSnapshotError::CheckpointIo(error) => {
            super::super::proof_state::classify(error)
        }
        NamespaceSnapshotError::Database(error) => RuntimeError::Database(error),
        NamespaceSnapshotError::SourceInvalidated => {
            RuntimeError::Target(domain::structure::TargetFailure::Conflicted {
                reason: domain::structure::ConflictReason::InputChanged,
            })
        }
        NamespaceSnapshotError::Unsupported(_) => {
            RuntimeError::Target(domain::structure::TargetFailure::UnsupportedFeature {
                capability: domain::structure::CapabilityKind::Namespace,
            })
        }
        NamespaceSnapshotError::PageBytes { required, limit } => {
            RuntimeError::Target(TargetFailure::ResourceLimit {
                resource: ResourceKind::Bytes,
                required,
                limit,
            })
        }
        NamespaceSnapshotError::PageRows { requested, limit } => {
            RuntimeError::Target(TargetFailure::ResourceLimit {
                resource: ResourceKind::ActiveWork,
                required: u64::from(requested),
                limit: u64::from(limit),
            })
        }
        error => RuntimeError::Io(std::io::Error::other(error)),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/native_namespace_errors.rs"]
mod tests;
