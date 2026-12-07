use domain::structure::{
    CancellationScope, CapabilityKind, ConflictReason, MetadataFailure, ResourceKind, TargetFailure,
};
use import_core::native_catalog_service::NativeCatalogError;

use super::super::RuntimeError;

pub(crate) fn catalog_error(error: NativeCatalogError) -> RuntimeError {
    match error {
        NativeCatalogError::Io(error) => super::super::proof_state::classify(error),
        NativeCatalogError::Database(persistence_sqlite::DbError::SourceRevisionChanged)
        | NativeCatalogError::CatalogResultChanged
        | NativeCatalogError::AcquisitionIdentity => {
            RuntimeError::conflicted(ConflictReason::InputChanged)
        }
        NativeCatalogError::Database(error) => database_error(error),
        NativeCatalogError::Namespace(error) => super::namespace::snapshot_error(error),
        NativeCatalogError::Operation(error) => command_error(error),
        NativeCatalogError::DerivedSource | NativeCatalogError::ObservationRequired => {
            RuntimeError::unsupported(CapabilityKind::Namespace)
        }
        error => RuntimeError::Io(std::io::Error::other(error)),
    }
}

fn command_error(error: transport::CommandError) -> RuntimeError {
    if error.code == "RESOURCE_BUSY" {
        return super::super::run_resources::RunResourceError::Admission(
            source_kernel::resource_budget::ResourceError::Busy,
        )
        .into();
    }
    if error.code == "RESOURCE_LIMIT" {
        return match error.details.and_then(|details| {
            let ResourceDetails::ResourceLimit {
                resource,
                required,
                limit,
            } = serde_json::from_value(*details).ok()?;
            let failure = TargetFailure::ResourceLimit {
                resource,
                required: decimal(&required)?,
                limit: decimal(&limit)?,
            };
            failure.validate().ok()?;
            Some(failure)
        }) {
            Some(failure @ TargetFailure::ResourceLimit { .. }) => RuntimeError::Target(failure),
            _ => RuntimeError::InvalidOutput,
        };
    }
    match error.category.as_str() {
        "cancelled" => RuntimeError::cancelled(CancellationScope::Target),
        "timeout" => RuntimeError::Target(TargetFailure::DeadlineExceeded),
        "io" if error.code == "SOURCE_REVISION_CHANGED" => {
            RuntimeError::conflicted(ConflictReason::InputChanged)
        }
        "io" => RuntimeError::Target(TargetFailure::IoUnavailable),
        "parser" => RuntimeError::corrupt(MetadataFailure::InvalidStructure),
        "unsupported" => RuntimeError::unsupported(CapabilityKind::Namespace),
        _ => RuntimeError::Io(std::io::Error::other(error.to_string())),
    }
}

#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum ResourceDetails {
    ResourceLimit {
        resource: ResourceKind,
        required: String,
        limit: String,
    },
}

fn decimal(value: &str) -> Option<u64> {
    let result = value.parse::<u64>().ok()?;
    (result.to_string() == value).then_some(result)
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
