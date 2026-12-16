use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::analysis_service::extraction::AnalysisBaseline;

pub(in crate::analysis_service::extraction) fn begin_streaming_from_baseline(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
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
    let layout = SourceCaseLayout::from_published_root(source.path(), source_id, &attempt)?;
    let (metadata, published) =
        super::metadata::capture_current(connection, baseline.read_scope(), cancel)?;
    let staged = PendingGeneration::create(&layout, metadata)?;
    let (store, verified_clone) =
        persistence_source::store::generation::clone_verified_generation_from_read_default(
            &source,
            baseline.snapshot(),
            source_id,
            &staged.path,
            cancel,
            progress,
        )
        .map_err(clone_error)?;
    super::metadata::merge_snapshot(baseline.read_scope(), &store, &published, cancel)?;
    if baseline.reference().is_none() {
        super::baseline_cleanup::clear_unconfirmed(&store, cancel)?;
    }
    if cancel.load(Ordering::Acquire) {
        return Err(AnalysisServiceError::Cancelled);
    }
    Ok(StreamingGeneration {
        store,
        original: baseline
            .confirmed_snapshot()
            .map(|snapshot| OriginalRecords {
                store: source,
                snapshot,
            }),
        staged,
        source_id: source_id.to_owned(),
        verified_clone,
        wrote_artifacts: AtomicBool::new(false),
        wrote_events: AtomicBool::new(false),
        report_summary_changed: AtomicBool::new(false),
    })
}
