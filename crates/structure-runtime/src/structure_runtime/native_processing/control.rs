use domain::structure::{ResourceKind, TargetFailure};
use import_core::native_processing_service::NativeProcessingError;

use super::super::{ExecutionContext, RuntimeError};

pub(super) fn check_active(context: &ExecutionContext<'_>) -> Result<(), RuntimeError> {
    source_kernel::source_runtime::range_view::check_active(
        context.cancel,
        context.request.resource_policy.deadline_unix_ms,
    )
    .map_err(super::super::proof_state::classify)
}

pub(super) fn output_budget(
    details: &serde_json::Value,
    context: &ExecutionContext<'_>,
) -> Result<(), RuntimeError> {
    let required = serde_json::to_vec(details)
        .map_err(|_| RuntimeError::InvalidOutput)?
        .len() as u64;
    let limit = context.request.resource_policy.page_bytes;
    if required > limit {
        return Err(RuntimeError::Target(TargetFailure::ResourceLimit {
            resource: ResourceKind::Bytes,
            required,
            limit,
        }));
    }
    Ok(())
}

pub(super) fn processing_error(error: NativeProcessingError) -> RuntimeError {
    use transport::ServiceErrorCategory;
    let cause: &(dyn std::error::Error + 'static) = match &error {
        NativeProcessingError::Resource(error) => error,
        error => error,
    };
    if let Some(failure) = super::super::proof_state::resource_failure(cause) {
        return RuntimeError::Target(failure);
    }
    let error = match error {
        NativeProcessingError::GenerationChanged => {
            return RuntimeError::Target(TargetFailure::Conflicted {
                reason: domain::structure::ConflictReason::InputChanged,
            });
        }
        NativeProcessingError::Io(error) => return super::super::proof_state::classify(error),
        error => error,
    };
    match error.category() {
        transport::ErrorCategory::Cancelled => RuntimeError::Target(TargetFailure::Cancelled {
            scope: domain::structure::CancellationScope::Source,
        }),
        transport::ErrorCategory::Timeout => RuntimeError::Target(TargetFailure::DeadlineExceeded),
        transport::ErrorCategory::Io => RuntimeError::Target(TargetFailure::IoUnavailable),
        transport::ErrorCategory::Parser => RuntimeError::Target(TargetFailure::CorruptMetadata {
            reason: domain::structure::MetadataFailure::InvalidStructure,
        }),
        transport::ErrorCategory::Unsupported => {
            RuntimeError::Target(TargetFailure::UnsupportedFeature {
                capability: domain::structure::CapabilityKind::Namespace,
            })
        }
        _ => RuntimeError::Io(std::io::Error::other(error)),
    }
}
