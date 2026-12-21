use app_services::cases::CaseReadAccess;
use app_services::import::global_import_activity;
use app_services::tasks as evidence_tasks;
use app_services::tasks::EvidenceTaskError;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::evidence_task::{EvidenceTaskRequest, EvidenceTaskResult, TaskInputIdentity};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::AppHandle;

pub(super) struct TaskContext {
    pub _access: crate::state::CaseAccess,
    pub root: PathBuf,
    pub db_path: PathBuf,
    pub case: domain::CaseId,
    pub app: AppHandle,
    pub plan: evidence_tasks::EvidenceTaskPlan,
    pub registry: Arc<app_services::analysis::RegistryBrowserRegistry>,
    pub bitlocker: Arc<app_services::bitlocker_service::BitLockerUnlockRegistry>,
    pub preview: Arc<app_services::evidence::PreviewRuntimeRegistry>,
    pub capabilities: Arc<app_services::import::StructureRunCapabilityPort>,
    pub projections: app_services::cases::CaseProjectionRuntime,
}
pub(super) fn run(
    ctx: Arc<TaskContext>,
    cancel: Arc<AtomicBool>,
    mut conn: app_services::cases::CaseWriteSession,
) -> crate::state::TaskResult {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        execute(&ctx, &mut conn, &cancel)
    }))
    .unwrap_or_else(|_| Err(EvidenceTaskError::InvalidState("Evidence task failed")));
    let result = complete_result(&ctx, &mut conn, result).map_err(|error| error.to_string())?;
    let projection_schedule = match &result {
        Ok(EvidenceTaskResult::NestedImport(_)) => {
            app_services::cases::recover_pending_case_projections(
                &ctx.projections,
                &conn,
                &ctx.case.0,
                &ctx.root,
            )
        }
        _ => Ok(None),
    };
    if let Err(error) = projection_schedule {
        tracing::warn!(%error, "Nested import completed but case projection scheduling failed");
    }
    let success = result.is_ok();
    let cancelled = result
        .as_ref()
        .err()
        .is_some_and(|error| error.category() == ErrorCategory::Cancelled);
    let events = &ctx.app;
    let id = &ctx.plan.task.task_id;
    if success {
        crate::events::event_bridge::emit_job_completed(
            events,
            &ctx.case.0,
            id,
            "Evidence task completed",
        );
    } else if cancelled {
        crate::events::event_bridge::emit_job_cancelled(
            events,
            &ctx.case.0,
            id,
            "Evidence task cancelled",
        );
    } else {
        crate::events::event_bridge::emit_job_failed(
            events,
            &ctx.case.0,
            id,
            "Evidence task failed",
        );
    }
    Ok(())
}

fn complete_result(
    context: &TaskContext,
    connection: &mut app_services::cases::CaseWriteSession,
    result: Result<EvidenceTaskResult, EvidenceTaskError>,
) -> Result<Result<EvidenceTaskResult, EvidenceTaskError>, EvidenceTaskError> {
    match evidence_tasks::finish(
        connection,
        &context.case,
        &context.plan.task.task_id,
        &context.plan.input,
        &result,
    ) {
        Ok(()) => Ok(result),
        Err(error) if result.is_ok() => {
            let failed = Err(error);
            evidence_tasks::finish(
                connection,
                &context.case,
                &context.plan.task.task_id,
                &context.plan.input,
                &failed,
            )?;
            Ok(failed)
        }
        Err(error) => Err(error),
    }
}
fn execute(
    ctx: &TaskContext,
    conn: &mut app_services::cases::CaseWriteSession,
    cancel: &Arc<AtomicBool>,
) -> Result<EvidenceTaskResult, EvidenceTaskError> {
    let _activity = global_import_activity().begin();
    if cancel.load(Ordering::Acquire) {
        return Err(EvidenceTaskError::Cancelled);
    }
    ctx.plan
        .input
        .validate(conn, &ctx.root, &ctx.case, &ctx.plan.request)?;
    let clock = Mutex::new(Instant::now() - Duration::from_secs(1));
    let progress = |bytes, total| {
        let mut last = clock.lock().unwrap_or_else(|error| error.into_inner());
        if last.elapsed() < Duration::from_millis(250) {
            return;
        }
        *last = Instant::now();
        if let Ok(mut conn) = app_services::cases::open_existing_case_db(&ctx.db_path) {
            if let Ok(Some(percent)) =
                evidence_tasks::progress(&mut conn, &ctx.case, &ctx.plan.task.task_id, bytes, total)
            {
                crate::events::event_bridge::emit_job_progress(
                    &ctx.app,
                    &ctx.case.0,
                    &ctx.plan.task.task_id,
                    percent,
                    "Processing evidence",
                );
            }
        }
    };
    ctx.plan.input.scope().with_case_fence(conn, |conn| {
        let result = dispatch(ctx, conn, cancel, &progress)?;
        ctx.plan.input.scope().validate_full()?;
        Ok(result)
    })
}

fn dispatch(
    ctx: &TaskContext,
    conn: &mut app_services::cases::CaseWriteSession,
    cancel: &Arc<AtomicBool>,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<EvidenceTaskResult, EvidenceTaskError> {
    match &ctx.plan.request {
        EvidenceTaskRequest::CarvePng(request) => app_services::tasks::execute_carving(
            conn,
            &ctx.root,
            &ctx.case,
            request,
            &ctx.plan.input,
            cancel,
            progress,
        )
        .map(EvidenceTaskResult::CarvePng),
        EvidenceTaskRequest::CarveZip(request) => app_services::tasks::execute_carving(
            conn,
            &ctx.root,
            &ctx.case,
            request,
            &ctx.plan.input,
            cancel,
            progress,
        )
        .map(EvidenceTaskResult::CarveZip),
        EvidenceTaskRequest::Digest(request) => app_services::tasks::execute_digest(
            conn,
            &ctx.root,
            &ctx.case,
            request,
            &ctx.plan.input,
            cancel,
            progress,
        )
        .map(EvidenceTaskResult::Digest),
        EvidenceTaskRequest::NestedImport(request) => execute_nested(ctx, conn, cancel, request),
        EvidenceTaskRequest::ContentIndex(_) => app_services::search::build(
            conn,
            &ctx.root,
            &ctx.case,
            &ctx.plan.input,
            cancel,
            &progress,
        )
        .map(EvidenceTaskResult::ContentIndex)
        .map_err(Into::into),
        EvidenceTaskRequest::RegistrySearch(request) => {
            let context = app_services::analysis::RegistryBrowserContext {
                case_conn: conn.read(),
                case_root: &ctx.root,
                case_id: &ctx.case,
                bitlocker: &ctx.bitlocker,
                preview: &ctx.preview,
            };
            let TaskInputIdentity::RegistrySession { session, .. } = &ctx.plan.task.input else {
                return Err(EvidenceTaskError::InvalidState(
                    "Registry task input is not session bound",
                ));
            };
            let (actual, _) = app_services::analysis::task_input_for_session(
                &ctx.registry,
                &context,
                &request.session_id,
            )?;
            if actual != *session || actual.file_ref != request.file_ref {
                return Err(EvidenceTaskError::InputChanged);
            }
            app_services::analysis::search_hive_with_cancel(
                &ctx.registry,
                &context,
                domain::registry_browser::RegistrySearchRequest {
                    session_id: request.session_id.clone(),
                    query: request.query.clone(),
                },
                cancel,
                &progress,
                transport::registry_browser::sizing(),
            )
            .map(super::operations::registry_page)
            .map(EvidenceTaskResult::RegistrySearch)
            .map_err(Into::into)
        }
    }
}

fn execute_nested(
    ctx: &TaskContext,
    conn: &mut app_services::cases::CaseWriteSession,
    cancel: &Arc<AtomicBool>,
    request: &domain::evidence_task::NestedImportRequest,
) -> Result<EvidenceTaskResult, EvidenceTaskError> {
    let events = Arc::new(crate::commands::import::events::TauriImportEventSink::new(
        &ctx.app,
        &ctx.case.0,
    ));
    let capabilities = ctx
        .capabilities
        .with_import_events(events.clone())
        .with_processing_progress(events.clone())
        .with_application_events(events);
    evidence_tasks::execute_nested(
        &ctx.root,
        &ctx.case,
        &ctx.plan,
        &capabilities,
        conn,
        cancel,
        request,
    )
}

#[cfg(test)]
#[path = "../../tests/unit/evidence_task_jobs/publication.rs"]
mod tests;
