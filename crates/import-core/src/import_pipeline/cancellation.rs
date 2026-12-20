use domain::import::CancellationState;
use persistence_sqlite::repositories::JobRepo;

use super::ImportEventSink;

pub(crate) fn emit_import_cancellation_state(
    event_sink: Option<&dyn ImportEventSink>,
    job_id: &domain::JobId,
    state: CancellationState,
    safe_to_close: bool,
    detail: &str,
) {
    super::emit::emit_job_cancellation(
        event_sink,
        &job_cancellation_dto(&job_id.0, state, safe_to_close, detail),
    );
}

pub fn job_cancellation_dto(
    job_id: &str,
    state: CancellationState,
    safe_to_close: bool,
    detail: &str,
) -> domain::import::JobCancellation {
    let now = chrono::Utc::now().to_rfc3339();
    domain::import::JobCancellation {
        job_id: job_id.to_string(),
        requested_at: Some(now.clone()),
        acknowledged_at: matches!(
            state,
            CancellationState::Acknowledged
                | CancellationState::Draining
                | CancellationState::Cancelled
                | CancellationState::TimedOut
        )
        .then_some(now),
        state,
        safe_to_close,
        detail: detail.to_string(),
    }
}

pub(crate) fn mark_import_cancelling(
    job_repo: &JobRepo<'_, persistence_sqlite::ReadWrite>,
    job_id: &domain::JobId,
    detail: &str,
) {
    if let Err(error) = job_repo.mark_cancelling(job_id, detail) {
        tracing::warn!("Failed to mark job {} as cancelling: {}", job_id.0, error);
    }
}

pub(crate) fn reject_cancelled_before_analysis(
    ctx: &super::context::ImportJobContext<'_>,
    data_source: &domain::DataSource,
) -> Result<(), crate::native_catalog_service::NativeCatalogError> {
    if !ctx.cancel_requested() {
        return ctx.check_active();
    }
    mark_import_cancelling(
        &JobRepo::new(&*ctx.conn),
        ctx.job_id,
        "Cancellation acknowledged before post-import analysis",
    );
    emit_import_cancellation_state(
        ctx.event_sink(),
        ctx.job_id,
        domain::import::CancellationState::Acknowledged,
        false,
        "Cancellation acknowledged before post-import analysis",
    );
    super::profile::emit_phase_profile(
        ctx,
        Some(&data_source.id),
        70,
        "Cancellation acknowledged: phase=enumeration".into(),
        (
            domain::import::ImportPhase::Enumerate,
            domain::import::ImportPhaseState::Cancelling,
        ),
        super::profile::phase_metrics(None, 0),
        Vec::new(),
    );
    Err(super::CatalogBuildError::Cancelled)
}
