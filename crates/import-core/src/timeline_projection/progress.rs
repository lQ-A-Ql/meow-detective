use super::TimelineProjectionError;
use persistence_source::SourceWriteAccess;
use std::sync::atomic::AtomicBool;

pub use domain::import::TimelineWork;
pub type TimelineProgressCallback<'a> = dyn Fn(TimelineWork, u64, Option<u64>) + 'a;

pub(super) fn prepare_generation(
    conn: &(impl SourceWriteAccess + ?Sized),
    source: &str,
    cancel: &AtomicBool,
    progress: Option<&TimelineProgressCallback<'_>>,
) -> Result<analysis_core::analysis_service::StagedSourceGeneration, TimelineProjectionError> {
    analysis_core::analysis_service::stage_source_generation_with_progress(
        conn,
        source,
        cancel,
        |update| {
            if let Some(progress) = progress {
                progress(TimelineWork::TimelineWorkspace, update.records_copied, None);
            }
        },
    )
    .map_err(|error| match error {
        analysis_core::analysis_service::AnalysisServiceError::Cancelled => {
            TimelineProjectionError::Cancelled
        }
        other => TimelineProjectionError::Other(other.to_string()),
    })
}
