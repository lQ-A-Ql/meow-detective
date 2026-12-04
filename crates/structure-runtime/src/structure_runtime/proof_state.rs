use std::{error::Error, io};

use domain::structure::{CancellationScope, ConflictReason, MetadataFailure, TargetFailure};

pub fn proof_failure(error: &io::Error) -> Option<TargetFailure> {
    use evidence_access::{
        source_runtime::content::ContentError, structure_access::TargetAccessError,
    };
    use source_kernel::source_runtime::{lease::SourceInvalidated, range_view::RangeReadError};
    if let Some(failure) = resource_failure(error) {
        return Some(failure);
    }
    if let Some(persistence_sqlite::DbError::SourceDependencyLimit {
        resource,
        required,
        limit,
    }) = error
        .get_ref()
        .and_then(|cause| cause.downcast_ref::<persistence_sqlite::DbError>())
    {
        return Some(TargetFailure::ResourceLimit {
            resource: *resource,
            required: *required,
            limit: *limit,
        });
    }
    if error.get_ref().is_some_and(|cause| {
        matches!(
            cause.downcast_ref::<persistence_sqlite::DbError>(),
            Some(persistence_sqlite::DbError::SourceRevisionChanged)
        ) || matches!(
            cause.downcast_ref::<TargetAccessError>(),
            Some(TargetAccessError::Database(
                persistence_sqlite::DbError::SourceRevisionChanged
            ))
        )
    }) {
        return Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        });
    }
    if let Some(TargetAccessError::Io(inner)) = error
        .get_ref()
        .and_then(|cause| cause.downcast_ref::<TargetAccessError>())
    {
        return proof_failure(inner);
    }
    if let Some(content) = error
        .get_ref()
        .and_then(|cause| cause.downcast_ref::<ContentError>())
    {
        return match content {
            ContentError::Io(inner) => proof_failure(inner),
            ContentError::Changed => Some(TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged,
            }),
            ContentError::Cancelled => Some(TargetFailure::Cancelled {
                scope: CancellationScope::Target,
            }),
            _ => None,
        };
    }
    if error
        .get_ref()
        .is_some_and(|cause| cause.is::<SourceInvalidated>())
    {
        return Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        });
    }
    if error
        .get_ref()
        .is_some_and(|cause| cause.is::<RangeReadError>())
    {
        return Some(TargetFailure::Cancelled {
            scope: CancellationScope::Target,
        });
    }
    Some(match error.kind() {
        io::ErrorKind::Interrupted => TargetFailure::Cancelled {
            scope: CancellationScope::Target,
        },
        io::ErrorKind::Other => return None,
        io::ErrorKind::InvalidData => TargetFailure::CorruptMetadata {
            reason: MetadataFailure::InvalidStructure,
        },
        io::ErrorKind::UnexpectedEof => TargetFailure::CorruptMetadata {
            reason: MetadataFailure::Truncated,
        },
        io::ErrorKind::TimedOut => TargetFailure::DeadlineExceeded,
        _ => TargetFailure::IoUnavailable,
    })
}

pub(super) fn resource_failure(error: &(dyn Error + 'static)) -> Option<TargetFailure> {
    use source_kernel::resource_budget::ResourceError;
    match ResourceError::find(error) {
        Some(ResourceError::DeadlineExceeded) => Some(TargetFailure::DeadlineExceeded),
        Some(ResourceError::Limit {
            resource,
            required,
            limit,
        }) => Some(TargetFailure::ResourceLimit {
            resource: *resource,
            required: *required,
            limit: *limit,
        }),
        _ => None,
    }
}

pub(super) fn classify(error: io::Error) -> super::RuntimeError {
    if matches!(
        source_kernel::resource_budget::ResourceError::find(&error),
        Some(source_kernel::resource_budget::ResourceError::Busy)
    ) {
        return super::run_resources::RunResourceError::Admission(
            source_kernel::resource_budget::ResourceError::Busy,
        )
        .into();
    }
    match proof_failure(&error) {
        Some(failure) => super::RuntimeError::Target(failure),
        None => super::RuntimeError::Io(error),
    }
}

pub(super) fn is_admission_busy(error: &super::RuntimeError) -> bool {
    matches!(
        error,
        super::RuntimeError::Resources(super::run_resources::RunResourceError::Admission(
            source_kernel::resource_budget::ResourceError::Busy
        ))
    )
}

pub(super) fn analysis_failure(
    error: &persistence_source::analysis_results::AnalysisResultError,
) -> Option<TargetFailure> {
    use persistence_source::analysis_results::AnalysisResultError;
    match error {
        AnalysisResultError::SourceChanged => Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        }),
        AnalysisResultError::Io(error) => proof_failure(error),
        _ => None,
    }
}
