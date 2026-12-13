use domain::structure::TargetFailure;
use import_core::native_processing_service::NativeProcessingError;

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
    if let Some(resource @ source_kernel::resource_budget::ResourceError::Busy) =
        source_kernel::resource_budget::ResourceError::find(cause)
    {
        return super::super::proof_state::classify((*resource).into_io());
    }
    if let Some(failure) = super::super::proof_state::resource_failure(cause) {
        return RuntimeError::Target(failure);
    }
    let error = match error {
        NativeProcessingError::GenerationChanged => {
            return RuntimeError::conflicted(domain::structure::ConflictReason::InputChanged);
        }
        NativeProcessingError::Io(error) => return super::super::proof_state::classify(error),
        error => error,
    };
    match error.category() {
        domain::error::ErrorCategory::Cancelled => {
            RuntimeError::cancelled(domain::structure::CancellationScope::Source)
        }
        domain::error::ErrorCategory::Timeout => {
            RuntimeError::Target(TargetFailure::DeadlineExceeded)
        }
        domain::error::ErrorCategory::Io => RuntimeError::Target(TargetFailure::IoUnavailable),
        domain::error::ErrorCategory::Parser => {
            RuntimeError::corrupt(domain::structure::MetadataFailure::InvalidStructure)
        }
        domain::error::ErrorCategory::Unsupported => {
            RuntimeError::unsupported(domain::structure::CapabilityKind::Namespace)
        }
        _ => RuntimeError::Io(std::io::Error::other(error)),
    }
}
