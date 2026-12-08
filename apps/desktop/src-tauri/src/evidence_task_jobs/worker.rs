use app_services::evidence_tasks;
use domain::evidence_task::{EvidenceTaskRequest, EvidenceTaskResult, TaskInputIdentity};
use import_core::import_scheduler::global_import_activity;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::AppHandle;
use transport::CommandError;

pub(super) struct TaskContext {
    pub _access: crate::state::case_database::CaseAccess,
    pub root: PathBuf,
    pub db_path: PathBuf,
    pub case: domain::CaseId,
    pub app: AppHandle,
    pub plan: evidence_tasks::EvidenceTaskPlan,
    pub registry: Arc<analysis_core::registry_browser_service::RegistryBrowserRegistry>,
    pub bitlocker: Arc<evidence_access::bitlocker_runtime::BitLockerUnlockRegistry>,
    pub preview: Arc<app_services::evidence::PreviewRuntimeRegistry>,
    pub capabilities: Arc<app_services::structure_run_capabilities::StructureRunCapabilityPort>,
}
pub(super) fn run(
    ctx: TaskContext,
    cancel: Arc<AtomicBool>,
) -> crate::state::task_manager::TaskResult {
    let conn = source_kernel::connection::open_existing_case_db(&ctx.db_path)
        .map_err(|error| error.to_string())?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        execute(&ctx, &conn, &cancel)
    }))
    .unwrap_or_else(|_| Err(CommandError::internal("Evidence task failed")));
    let success = result.is_ok();
    let cancelled = result
        .as_ref()
        .err()
        .is_some_and(|error| error.category == "cancelled");
    evidence_tasks::finish(&conn, &ctx.case, &ctx.plan.task.task_id, result)
        .map_err(|error| error.message)?;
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
fn execute(
    ctx: &TaskContext,
    conn: &rusqlite::Connection,
    cancel: &Arc<AtomicBool>,
) -> Result<EvidenceTaskResult, CommandError> {
    let _activity = global_import_activity().begin();
    if cancel.load(Ordering::Acquire) {
        return Err(CommandError::cancelled("Evidence task cancelled"));
    }
    ctx.plan
        .input
        .validate(conn, &ctx.root, &ctx.case, &ctx.plan.request)?;
    if !persistence_sqlite::repositories::mcp_task_binding_repo::McpTaskBindingRepo::new(conn)
        .start_job(&domain::JobId(ctx.plan.task.task_id.clone()))
        .map_err(CommandError::from_typed_service_error)?
    {
        return Err(CommandError::cancelled(
            "Evidence task cancelled before execution",
        ));
    }
    let clock = Mutex::new(Instant::now() - Duration::from_secs(1));
    let progress = |bytes, total| {
        let mut last = clock.lock().unwrap_or_else(|error| error.into_inner());
        if last.elapsed() < Duration::from_millis(250) {
            return;
        }
        *last = Instant::now();
        if let Ok(conn) = source_kernel::connection::open_existing_case_db(&ctx.db_path) {
            if let Ok(percent) =
                evidence_tasks::progress(&conn, &ctx.case, &ctx.plan.task.task_id, bytes, total)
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
    let _fence = ctx.plan.input.scope.fence_connection(conn);
    let result = dispatch(ctx, conn, cancel, &progress)?;
    ctx.plan
        .input
        .scope
        .validate_full()
        .map_err(CommandError::from_service_error)?;
    Ok(result)
}

fn dispatch(
    ctx: &TaskContext,
    conn: &rusqlite::Connection,
    cancel: &Arc<AtomicBool>,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<EvidenceTaskResult, CommandError> {
    match &ctx.plan.request {
        EvidenceTaskRequest::CarvePng(request) => app_services::evidence_tasks::execute_carving(
            conn,
            &ctx.root,
            &ctx.case,
            request,
            &ctx.plan.input,
            false,
            cancel,
            progress,
        )
        .map(EvidenceTaskResult::CarvePng),
        EvidenceTaskRequest::CarveZip(request) => app_services::evidence_tasks::execute_carving(
            conn,
            &ctx.root,
            &ctx.case,
            request,
            &ctx.plan.input,
            true,
            cancel,
            progress,
        )
        .map(EvidenceTaskResult::CarveZip),
        EvidenceTaskRequest::Digest(request) => app_services::evidence_tasks::execute_digest(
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
        EvidenceTaskRequest::ContentIndex(_) => app_services::content_index_service::build(
            conn,
            &ctx.root,
            &ctx.case,
            &ctx.plan.input,
            cancel,
            &progress,
        )
        .map(EvidenceTaskResult::ContentIndex),
        EvidenceTaskRequest::RegistrySearch(request) => {
            let context = analysis_core::registry_browser_service::RegistryBrowserContext {
                case_conn: conn,
                case_root: &ctx.root,
                case_id: &ctx.case,
                bitlocker: &ctx.bitlocker,
                preview: &ctx.preview,
            };
            let TaskInputIdentity::RegistrySession { session, .. } = &ctx.plan.task.input else {
                return Err(CommandError::internal(
                    "Registry task input is not session bound",
                ));
            };
            let (actual, _) = analysis_core::registry_browser_service::task_input_for_session(
                &ctx.registry,
                &context,
                &request.session_id,
            )
            .map_err(CommandError::from_typed_service_error)?;
            if actual != *session || actual.file_ref != request.file_ref {
                return Err(CommandError::security(
                    "Registry search source differs from its session",
                ));
            }
            analysis_core::registry_browser_service::search_hive_with_cancel(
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
            .map_err(CommandError::from_typed_service_error)
        }
    }
}

fn execute_nested(
    ctx: &TaskContext,
    conn: &rusqlite::Connection,
    cancel: &Arc<AtomicBool>,
    request: &domain::evidence_task::NestedImportRequest,
) -> Result<EvidenceTaskResult, CommandError> {
    let TaskInputIdentity::Source {
        input_fingerprint, ..
    } = &ctx.plan.task.input
    else {
        return Err(CommandError::internal("Nested input is not source bound"));
    };
    let prepared = app_services::nested_evidence_service::register_fixed_vhd_range(
        conn,
        &ctx.root,
        &ctx.case,
        &request.file_ref,
        input_fingerprint,
        cancel,
    )
    .map_err(CommandError::from_typed_service_error)?;
    let mut result = prepared.result;
    let prepared_probe = prepared.probe;
    let (source, storage) = nested_source(ctx, conn, &result.derived_data_source_id)?;
    if storage.import_state == "ready" {
        result.import_state = "ready".into();
        result.import_job_id = Some(ctx.plan.task.task_id.clone());
        return Ok(EvidenceTaskResult::NestedImport(result));
    }
    let platform = storage
        .platform
        .parse::<domain::DataSourcePlatform>()
        .map_err(CommandError::from_service_error)?;
    let mut config =
        import_core::import_precheck::ImportSourceConfig::for_nested_range(&source, platform);
    config.prepared_probe = prepared_probe;
    let job = domain::JobId(ctx.plan.task.task_id.clone());
    let events = Arc::new(crate::commands::import::events::TauriImportEventSink::new(
        &ctx.app,
        &ctx.case.0,
    ));
    let capabilities: Arc<dyn structure_runtime::structure_runtime::RuntimeCapabilityPort> =
        Arc::new(
            ctx.capabilities
                .with_import_events(events.clone())
                .with_processing_progress(events.clone())
                .with_application_events(events),
        );
    let run = structure_runtime::structure_import_service::submit_structure_import_for_task(
        structure_runtime::structure_import_service::StructureImportRequest {
            connection: conn,
            case_root: &ctx.root,
            case_id: &ctx.case,
            job_id: &job,
            client_request_key: &job.0,
            sources: vec![config],
            evidence_set: None,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: import_core::import_analysis::ImportAnalysisMode::MetadataOnly,
        },
        &job.0,
    )
    .map_err(CommandError::from_typed_service_error)?;
    let state = structure_runtime::structure_run_control_service::execute_and_publish(
        structure_runtime::structure_run_service::StructureRunExecution {
            connection: conn,
            case_root: &ctx.root,
            active_case_id: &ctx.case,
            owner: &run.run.registration.owner,
            cancel,
            capabilities: capabilities.as_ref(),
        },
        None,
        || {},
    )
    .map_err(CommandError::from_typed_service_error)?;
    result.import_state = match state {
        domain::structure::RunState::Succeeded => "ready",
        domain::structure::RunState::Partial => "partial",
        domain::structure::RunState::Cancelled => {
            return Err(CommandError::cancelled("Nested import cancelled"));
        }
        _ => return Err(CommandError::parser("Nested import failed")),
    }
    .into();
    result.import_job_id = Some(ctx.plan.task.task_id.clone());
    Ok(EvidenceTaskResult::NestedImport(result))
}

fn nested_source(
    context: &TaskContext,
    connection: &rusqlite::Connection,
    source_id: &str,
) -> Result<
    (
        domain::DataSource,
        persistence_sqlite::repositories::datasource_repo::DataSourceStorage,
    ),
    CommandError,
> {
    let repository =
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(connection);
    let source = repository
        .find_by_case(&context.case)
        .map_err(CommandError::from_service_error)?
        .into_iter()
        .find(|source| source.id.0 == source_id)
        .ok_or_else(|| CommandError::not_found("Derived source"))?;
    let storage = repository
        .find_storage(&source.id)
        .map_err(CommandError::from_service_error)?
        .ok_or_else(|| CommandError::not_found("Derived source storage"))?;
    Ok((source, storage))
}
