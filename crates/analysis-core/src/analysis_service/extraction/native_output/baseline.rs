use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::analysis_service::extraction::AnalysisBaseline;

pub(in crate::analysis_service::extraction) fn begin_streaming_from_baseline(
    connection: &Connection,
    source_id: &str,
    baseline: &AnalysisBaseline,
    cancel: &AtomicBool,
    progress: impl FnMut(SourceCloneProgress),
) -> Result<StreamingGeneration, AnalysisServiceError> {
    crate::analysis_service::cancellation::ensure_not_cancelled(cancel)?;
    if persistence_source::control::identity::source_id(connection)?.as_deref() != Some(source_id) {
        return Err(AnalysisServiceError::InvalidInput(
            "analysis output source differs".into(),
        ));
    }
    let source = baseline.store().clone();
    let attempt = format!("analysis-{}", Uuid::new_v4());
    let layout = SourceCaseLayout::from_published_store(&source, source_id, &attempt)?;
    let mut staged = StagedGeneration::create(&layout, &source)?;
    staged.parent_generation =
        persistence_source::control::generation::generation_name(connection)?;
    let (store, verified_clone) =
        persistence_source::fjall::clone_verified_generation_with_control(
            &source,
            baseline.snapshot(),
            source_id,
            &staged.path,
            DatabaseConfig::default(),
            cancel,
            progress,
        )
        .map_err(clone_error)?;
    if baseline.reference().is_none() {
        super::baseline_cleanup::clear_unconfirmed(&store, cancel)?;
    }
    if cancel.load(Ordering::Acquire) {
        return Err(AnalysisServiceError::Cancelled);
    }
    Ok(StreamingGeneration {
        store,
        original: source,
        staged,
        source_id: source_id.to_owned(),
        verified_clone,
        wrote_artifacts: AtomicBool::new(false),
        wrote_events: AtomicBool::new(false),
        report_summary_changed: AtomicBool::new(false),
    })
}
