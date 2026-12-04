use persistence_sqlite::repositories::job_repo::JobRepo;
use transport::dto::CancellationStateDto;

use super::ImportEventSink;

pub(crate) fn emit_import_cancellation_state(
    event_sink: Option<&dyn ImportEventSink>,
    job_id: &domain::JobId,
    state: CancellationStateDto,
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
    state: CancellationStateDto,
    safe_to_close: bool,
    detail: &str,
) -> transport::dto::JobCancellationDto {
    let now = chrono::Utc::now().to_rfc3339();
    transport::dto::JobCancellationDto {
        job_id: job_id.to_string(),
        requested_at: Some(now.clone()),
        acknowledged_at: matches!(
            state,
            CancellationStateDto::Acknowledged
                | CancellationStateDto::Draining
                | CancellationStateDto::Cancelled
                | CancellationStateDto::TimedOut
        )
        .then_some(now),
        state,
        safe_to_close,
        detail: detail.to_string(),
    }
}

pub(crate) fn mark_import_cancelling(job_repo: &JobRepo<'_>, job_id: &domain::JobId, detail: &str) {
    if let Err(error) = job_repo.mark_cancelling(job_id, detail) {
        tracing::warn!("Failed to mark job {} as cancelling: {}", job_id.0, error);
    }
}

pub(crate) fn reject_cancelled_before_analysis(
    ctx: &super::context::ImportJobContext<'_>,
    data_source: &domain::DataSource,
) -> Result<(), transport::CommandError> {
    if !ctx.cancel_requested() {
        return ctx.check_active();
    }
    mark_import_cancelling(
        &ctx.job_repo,
        ctx.job_id,
        "Cancellation acknowledged before post-import analysis",
    );
    emit_import_cancellation_state(
        ctx.event_sink(),
        ctx.job_id,
        transport::dto::CancellationStateDto::Acknowledged,
        false,
        "Cancellation acknowledged before post-import analysis",
    );
    super::profile::emit_import_profile_progress(
        ctx.event_sink(),
        ctx.job_id,
        ctx.case_id,
        Some(&data_source.id),
        70,
        "Cancellation acknowledged: phase=enumeration",
        true,
    );
    Err(transport::CommandError::cancelled(
        "Import cancelled by user",
    ))
}
