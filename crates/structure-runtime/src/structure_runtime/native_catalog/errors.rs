use domain::structure::{
    CancellationScope, CapabilityKind, ConflictReason, MetadataFailure, ResourceKind, TargetFailure,
};
use import_core::native_catalog_service::NativeCatalogError;
use transport::dto::StructureGoalResourceKindDto;

use super::super::RuntimeError;

pub(crate) fn catalog_error(error: NativeCatalogError) -> RuntimeError {
    match error {
        NativeCatalogError::Io(error) => super::super::proof_state::classify(error),
        NativeCatalogError::Database(persistence_sqlite::DbError::SourceRevisionChanged)
        | NativeCatalogError::CatalogResultChanged
        | NativeCatalogError::AcquisitionIdentity => {
            RuntimeError::Target(TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged,
            })
        }
        NativeCatalogError::Database(error) => database_error(error),
        NativeCatalogError::Namespace(error) => super::namespace::snapshot_error(error),
        NativeCatalogError::Operation(error) => command_error(error),
        NativeCatalogError::DerivedSource | NativeCatalogError::ObservationRequired => {
            unsupported()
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
            let transport::dto::StructureGoalTargetDiagnosticDto::ResourceLimit {
                resource,
                required,
                limit,
            } = serde_json::from_value(*details).ok()?
            else {
                return None;
            };
            let failure = TargetFailure::ResourceLimit {
                resource: match resource {
                    StructureGoalResourceKindDto::Bytes => ResourceKind::Bytes,
                    StructureGoalResourceKindDto::Metadata => ResourceKind::Metadata,
                    StructureGoalResourceKindDto::Readers => ResourceKind::Readers,
                    StructureGoalResourceKindDto::Handles => ResourceKind::Handles,
                    StructureGoalResourceKindDto::Workers => ResourceKind::Workers,
                    StructureGoalResourceKindDto::Cpu => ResourceKind::Cpu,
                    StructureGoalResourceKindDto::Catalogs => ResourceKind::Catalogs,
                    StructureGoalResourceKindDto::IoDomains => ResourceKind::IoDomains,
                    StructureGoalResourceKindDto::ActiveWork => ResourceKind::ActiveWork,
                    StructureGoalResourceKindDto::DependencyDepth => ResourceKind::DependencyDepth,
                    StructureGoalResourceKindDto::MappingNodes => ResourceKind::MappingNodes,
                    StructureGoalResourceKindDto::ReadOperations => ResourceKind::ReadOperations,
                    StructureGoalResourceKindDto::DependencyEdges => ResourceKind::DependencyEdges,
                },
                required: required.parse().ok()?,
                limit: limit.parse().ok()?,
            };
            failure.validate().ok()?;
            Some(failure)
        }) {
            Some(failure @ TargetFailure::ResourceLimit { .. }) => RuntimeError::Target(failure),
            _ => RuntimeError::InvalidOutput,
        };
    }
    match error.category.as_str() {
        "cancelled" => RuntimeError::Target(TargetFailure::Cancelled {
            scope: CancellationScope::Target,
        }),
        "timeout" => RuntimeError::Target(TargetFailure::DeadlineExceeded),
        "io" if error.code == "SOURCE_REVISION_CHANGED" => {
            RuntimeError::Target(TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged,
            })
        }
        "io" => RuntimeError::Target(TargetFailure::IoUnavailable),
        "parser" => RuntimeError::Target(TargetFailure::CorruptMetadata {
            reason: MetadataFailure::InvalidStructure,
        }),
        "unsupported" => unsupported(),
        _ => RuntimeError::Io(std::io::Error::other(error.to_string())),
    }
}

pub(super) fn published_io_error(error: std::io::Error) -> RuntimeError {
    if matches!(
        source_kernel::resource_budget::ResourceError::find(&error),
        Some(source_kernel::resource_budget::ResourceError::Busy)
    ) {
        return RuntimeError::Target(TargetFailure::IoUnavailable);
    }
    super::super::proof_state::classify(error)
}

pub(in crate::structure_runtime) fn database_error(
    error: persistence_sqlite::DbError,
) -> RuntimeError {
    match error {
        persistence_sqlite::DbError::SourceDependencyLimit {
            resource,
            required,
            limit,
        } => RuntimeError::Target(TargetFailure::ResourceLimit {
            resource,
            required,
            limit,
        }),
        persistence_sqlite::DbError::SourceRevisionChanged => {
            RuntimeError::Target(TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged,
            })
        }
        persistence_sqlite::DbError::Io(error) => super::super::proof_state::classify(error),
        persistence_sqlite::DbError::ReadCancelled => {
            RuntimeError::Target(TargetFailure::Cancelled {
                scope: CancellationScope::Source,
            })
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

fn unsupported() -> RuntimeError {
    RuntimeError::Target(TargetFailure::UnsupportedFeature {
        capability: CapabilityKind::Namespace,
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/native_catalog_errors.rs"]
mod tests;
