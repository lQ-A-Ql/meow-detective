use domain::JobId;
use tauri::AppHandle;
use transport::CommandError;

pub(crate) struct AnalysisTaskOutcome<T> {
    pub(super) value: T,
    warning_count: u32,
    failed_count: u32,
    published: bool,
}

impl<T> AnalysisTaskOutcome<T> {
    pub(crate) fn published(value: T) -> Self {
        Self {
            published: true,
            ..Self::with_counts(value, 0, 0)
        }
    }

    pub(crate) fn with_counts(value: T, warning_count: u32, failed_count: u32) -> Self {
        Self {
            value,
            warning_count,
            failed_count,
            published: false,
        }
    }
}

pub(super) fn settle<T>(
    connection: &mut app_services::cases::CaseWriteSession,
    case_id: &str,
    job: &JobId,
    kind: &str,
    app: Option<&AppHandle>,
    outcome: &AnalysisTaskOutcome<T>,
) -> Result<(), CommandError> {
    if outcome.published {
        super::emit_completed(app, case_id, &job.0, &format!("{kind} completed"));
        return Ok(());
    }
    let detail = app_services::tasks::settle_analysis_job(
        connection,
        job,
        kind,
        outcome.warning_count,
        outcome.failed_count,
    )
    .map_err(CommandError::from_typed_service_error)?;
    if outcome.failed_count > 0 {
        if let Some(app) = app {
            crate::events::event_bridge::emit_job_failed(app, case_id, &job.0, &detail);
        }
    } else {
        super::emit_completed(app, case_id, &job.0, &detail);
    }
    Ok(())
}
