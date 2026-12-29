use crate::runs::NativeProcessingError;
use domain::structure::TargetFailure;

use super::super::RuntimeError;

#[cfg(test)]
#[path = "../../../tests/unit/native_processing_resource_errors.rs"]
mod tests;

pub(super) fn processing_error(error: NativeProcessingError) -> RuntimeError {
    use domain::error::ServiceErrorCategory;
    let cause: &(dyn std::error::Error + 'static) = match &error {
        NativeProcessingError::Resource(error) => error,
        error => error,
    };
    if let Some(resource @ source_kernel::resources::ResourceError::Busy) =
        source_kernel::resources::ResourceError::find(cause)
    {
        return super::super::proof_state::classify((*resource).into_io());
    }
    if let Some(failure) = super::super::proof_state::resource_failure(cause) {
        return RuntimeError::Target(failure);
    }
    let category = error.category();
    let has_resource_error = source_kernel::resources::ResourceError::find(cause).is_some();
    let meta = sanitized_error_meta(&error);
    let error = match error {
        NativeProcessingError::GenerationChanged => {
            return RuntimeError::conflicted(domain::structure::ConflictReason::InputChanged);
        }
        NativeProcessingError::Io(error) => {
            let mapped = super::super::proof_state::classify(error);
            if !super::super::proof_state::is_admission_busy(&mapped) {
                match &mapped {
                    RuntimeError::Target(TargetFailure::IoUnavailable) => {
                        log_sanitized_failure(
                            category,
                            has_resource_error,
                            false,
                            "io_unavailable",
                            meta,
                        );
                    }
                    RuntimeError::Io(_) => {
                        log_sanitized_failure(
                            category,
                            has_resource_error,
                            false,
                            "runtime_io",
                            meta,
                        );
                    }
                    _ => {}
                }
            }
            return mapped;
        }
        error => error,
    };
    match category {
        domain::error::ErrorCategory::Cancelled => {
            RuntimeError::cancelled(domain::structure::CancellationScope::Source)
        }
        domain::error::ErrorCategory::Timeout => {
            RuntimeError::Target(TargetFailure::DeadlineExceeded)
        }
        domain::error::ErrorCategory::Io => {
            log_sanitized_failure(category, has_resource_error, false, "io_unavailable", meta);
            RuntimeError::Target(TargetFailure::IoUnavailable)
        }
        domain::error::ErrorCategory::Parser => {
            RuntimeError::corrupt(domain::structure::MetadataFailure::InvalidStructure)
        }
        domain::error::ErrorCategory::Unsupported => {
            RuntimeError::unsupported(domain::structure::CapabilityKind::Namespace)
        }
        _ => {
            log_sanitized_failure(category, has_resource_error, false, "runtime_io", meta);
            RuntimeError::Io(std::io::Error::other(error))
        }
    }
}

fn sanitized_error_meta(
    error: &NativeProcessingError,
) -> (&'static str, Option<std::io::ErrorKind>, Option<i32>) {
    use import_core::processing::ImportAnalysisError;
    match error {
        NativeProcessingError::Io(io_error) => {
            ("io", Some(io_error.kind()), io_error.raw_os_error())
        }
        NativeProcessingError::Search(ImportAnalysisError::Io(io_error)) => {
            ("search.io", Some(io_error.kind()), io_error.raw_os_error())
        }
        NativeProcessingError::Search(ImportAnalysisError::Persistence(
            persistence_sqlite::DbError::Io(io_error),
        )) => (
            "search.persistence",
            Some(io_error.kind()),
            io_error.raw_os_error(),
        ),
        NativeProcessingError::Search(ImportAnalysisError::Persistence(_)) => {
            ("search.persistence", None, None)
        }
        NativeProcessingError::Search(ImportAnalysisError::Storage(_)) => {
            ("search.storage", None, None)
        }
        NativeProcessingError::Search(ImportAnalysisError::Evidence(_)) => {
            ("search.evidence", None, None)
        }
        NativeProcessingError::Search(ImportAnalysisError::Other(_)) => {
            ("search.other", None, None)
        }
        NativeProcessingError::Storage(_) => ("storage", None, None),
        NativeProcessingError::Database(persistence_sqlite::DbError::Io(io_error)) => {
            ("database", Some(io_error.kind()), io_error.raw_os_error())
        }
        NativeProcessingError::Database(_) => ("database", None, None),
        NativeProcessingError::Analysis(_) => ("analysis", None, None),
        NativeProcessingError::Evidence(_) => ("evidence", None, None),
        NativeProcessingError::ArtifactReadFailures { .. } => {
            ("artifact_read_failures", None, None)
        }
        NativeProcessingError::Timeline(_) => ("timeline", None, None),
        _ => ("other", None, None),
    }
}

fn log_sanitized_failure(
    category: domain::error::ErrorCategory,
    has_resource_error: bool,
    is_busy: bool,
    mapped: &'static str,
    meta: (&'static str, Option<std::io::ErrorKind>, Option<i32>),
) {
    let (variant, io_kind, os_error) = meta;
    tracing::warn!(
        category = ?category,
        has_resource_error,
        is_busy,
        mapped,
        variant,
        io_kind = ?io_kind,
        os_error = ?os_error,
        "Native processing error folded to terminal IO classification"
    );
}
