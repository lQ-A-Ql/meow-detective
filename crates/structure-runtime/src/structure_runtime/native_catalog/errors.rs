use domain::structure::{CancellationScope, CapabilityKind, ConflictReason, TargetFailure};
use import_core::native_catalog_service::NativeCatalogError;
use source_kernel::resource_budget::ResourceError;

use super::super::RuntimeError;

pub(crate) fn catalog_error(error: NativeCatalogError) -> RuntimeError {
    if let Some(resource) = ResourceError::find(&error) {
        return resource_error(*resource);
    }
    match error {
        NativeCatalogError::Io(error) => super::super::proof_state::classify(error),
        NativeCatalogError::Database(persistence_sqlite::DbError::SourceRevisionChanged)
        | NativeCatalogError::CatalogResultChanged
        | NativeCatalogError::AcquisitionIdentity => {
            RuntimeError::conflicted(ConflictReason::InputChanged)
        }
        NativeCatalogError::Database(error) => database_error(error),
        NativeCatalogError::Namespace(error) => super::namespace::snapshot_error(error),
        NativeCatalogError::DerivedSource | NativeCatalogError::ObservationRequired => {
            RuntimeError::unsupported(CapabilityKind::Namespace)
        }
        error => RuntimeError::Io(std::io::Error::other(error)),
    }
}

fn resource_error(error: ResourceError) -> RuntimeError {
    match error {
        ResourceError::Busy => {
            super::super::run_resources::RunResourceError::Admission(error).into()
        }
        ResourceError::Cancelled => RuntimeError::cancelled(CancellationScope::Target),
        ResourceError::DeadlineExceeded => RuntimeError::Target(TargetFailure::DeadlineExceeded),
        ResourceError::Limit {
            resource,
            required,
            limit,
        } => {
            let failure = TargetFailure::ResourceLimit {
                resource,
                required,
                limit,
            };
            match failure.validate() {
                Ok(()) => RuntimeError::Target(failure),
                Err(_) => RuntimeError::InvalidOutput,
            }
        }
    }
}

pub(in crate::structure_runtime) fn database_error(
    error: persistence_sqlite::DbError,
) -> RuntimeError {
    match error {
        persistence_sqlite::DbError::SourceDependencyLimit {
            resource,
            required,
            limit,
        } => RuntimeError::resource_limit(resource, required, limit),
        persistence_sqlite::DbError::SourceRevisionChanged => {
            RuntimeError::conflicted(ConflictReason::InputChanged)
        }
        persistence_sqlite::DbError::Io(error) => super::super::proof_state::classify(error),
        persistence_sqlite::DbError::ReadCancelled => {
            RuntimeError::cancelled(CancellationScope::Source)
        }
        persistence_sqlite::DbError::ReadTimedOut => {
            RuntimeError::Target(TargetFailure::DeadlineExceeded)
        }
        persistence_sqlite::DbError::Sqlite(rusqlite::Error::SqliteFailure(code, _))
            if matches!(
                code.code,
                rusqlite::ErrorCode::CannotOpen | rusqlite::ErrorCode::SystemIoFailure
            ) =>
        {
            RuntimeError::Target(TargetFailure::IoUnavailable)
        }
        error => RuntimeError::Database(error),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/native_catalog_errors.rs"]
mod tests;
