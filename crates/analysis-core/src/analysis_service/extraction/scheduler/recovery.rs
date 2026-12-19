use std::sync::atomic::AtomicBool;

use crate::analysis_service::{cancellation::ensure_not_cancelled, AnalysisServiceError};

use super::PayloadAdmissionError;

/// Retry a staging attempt that has fully unwound. Only local scheduler
/// contention uses the serial lane; real pool exhaustion and I/O errors keep
/// their existing semantics. The retry is bounded to one fresh attempt.
pub(crate) fn retry_payload_contention<T>(
    max_workers: Option<usize>,
    cancel: &AtomicBool,
    mut attempt: impl FnMut(Option<usize>) -> Result<T, AnalysisServiceError>,
) -> Result<T, AnalysisServiceError> {
    let result = attempt(max_workers);
    if max_workers == Some(1)
        || !result.as_ref().is_err_and(|error| {
            matches!(error, AnalysisServiceError::Io(error)
            if matches!(
                error.get_ref().and_then(|cause| cause.downcast_ref::<PayloadAdmissionError>()),
                Some(PayloadAdmissionError::WindowFull)
            ))
        })
    {
        return result;
    }
    ensure_not_cancelled(cancel)?;
    tracing::warn!("Analysis payload contention; retrying the unpublished attempt with one worker");
    attempt(Some(1))
}
