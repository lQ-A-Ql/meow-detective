use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use app_services::import_job_coordinator::{submit, ImportSubmission, ImportSubmissionEvents};
use app_services::{active_case, cluster_service, import_analysis};
use tauri::AppHandle;
use transport::CommandError;

use super::super::background_job::{
    cancel_browseable_evidence_set_job, complete_browseable_evidence_set_job,
    continue_derived_source_processing, fail_browseable_evidence_set_job,
    run_background_linux_evidence_set_import_with_scheduler, BackgroundDerivedSourceProcessingJob,
    BackgroundLinuxEvidenceSetImportJob,
};
use super::super::events::TauriImportEventSink;
use crate::state::TaskScope;

pub(super) fn schedule_linux_evidence_set_import_for_active_case(
    active: &active_case::ActiveCase,
    plan: cluster_service::LinuxEvidenceSetImportPlan,
    app: Option<&AppHandle>,
    task_manager: Arc<crate::state::TaskManager>,
    max_import_workers: Option<usize>,
    max_analysis_workers: Option<usize>,
    analysis_mode: import_analysis::ImportAnalysisMode,
) -> Result<String, CommandError> {
    let case_id = active.meta.id.clone();
    let case_root = active.case_root.clone();
    let db_path = active.db_path();
    let import_set_name = plan.import_set_name.clone();
    let member_count = plan.members.len();
    let connection = app_services::connection::open_existing_case_db(&db_path)
        .map_err(app_services::connection::command_error_from_db)?;
    let events = app.map(TauriImportEventSink::new);
    let app_handle = app.cloned();
    let processing_task_manager = task_manager.clone();
    submit(
        ImportSubmission {
            connection: &connection,
            case_id: &active.meta.id,
            tasks: &task_manager,
            kind: "Import Linux evidence set",
            detail: &format!(
                "Queued Linux evidence-set import for {import_set_name} ({member_count} images)"
            ),
            events: events
                .as_ref()
                .map(|events| events as &dyn ImportSubmissionEvents),
        },
        move |job_id, cancel| {
            let processing_group_id = job_id.0.clone();
            let background_job = BackgroundLinuxEvidenceSetImportJob {
                db_path,
                case_id,
                case_root,
                plan,
                job_id,
                max_import_workers,
                max_analysis_workers,
                analysis_mode,
            };
            move || {
                run_evidence_set_background(
                    background_job,
                    app_handle,
                    cancel,
                    processing_task_manager,
                    processing_group_id,
                )
            }
        },
    )
}

fn run_evidence_set_background(
    job: BackgroundLinuxEvidenceSetImportJob,
    app: Option<AppHandle>,
    cancel: Arc<AtomicBool>,
    task_manager: Arc<crate::state::TaskManager>,
    group_id: String,
) -> Result<(), String> {
    let Some(outcome) = run_background_linux_evidence_set_import_with_scheduler(
        job,
        app.as_ref(),
        cancel.clone(),
        Some(Arc::clone(&task_manager)),
    )
    .map_err(|error| error.message)?
    else {
        return Ok(());
    };
    if cancel.load(Ordering::Acquire) {
        cancel_browseable_evidence_set_job(
            &outcome,
            app.as_ref(),
            "Linux evidence-set import cancelled before derived processing admission",
        );
        return Ok(());
    }
    for data_source_id in outcome.processing.source_ids.iter().cloned() {
        if cancel.load(Ordering::Acquire) {
            task_manager.cancel(&group_id);
            cancel_browseable_evidence_set_job(
                &outcome,
                app.as_ref(),
                "Linux evidence-set import cancelled during derived processing admission",
            );
            return Ok(());
        }
        if let Err(error) = schedule_derived_processing(
            &task_manager,
            &group_id,
            &outcome.processing,
            data_source_id,
        ) {
            task_manager.cancel(&group_id);
            fail_browseable_evidence_set_job(&outcome, app.as_ref(), &error.message);
            return Err(error.message);
        }
    }
    complete_browseable_evidence_set_job(&outcome, app.as_ref()).map_err(|error| error.message)?;
    Ok(())
}

fn schedule_derived_processing(
    task_manager: &crate::state::TaskManager,
    group_id: &str,
    processing: &BackgroundDerivedSourceProcessingJob,
    data_source_id: domain::DataSourceId,
) -> Result<(), CommandError> {
    let data_source_id_value = data_source_id.0.clone();
    let task_id = format!("{group_id}:derived-processing:{data_source_id_value}");
    let scope = TaskScope::data_source(
        processing.case_id.0.clone(),
        data_source_id_value.clone(),
        group_id,
    );
    let job = BackgroundDerivedSourceProcessingJob {
        db_path: processing.db_path.clone(),
        case_id: processing.case_id.clone(),
        case_root: processing.case_root.clone(),
        import_set_id: processing.import_set_id.clone(),
        source_ids: vec![data_source_id],
    };
    let cancel_token = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel_token);
    task_manager
        .spawn_scoped_heavy(task_id.clone(), scope, cancel_token, move || {
            continue_derived_source_processing(&job, &worker_cancel).map_err(|error| {
                tracing::warn!(
                    import_set_id = %job.import_set_id,
                    data_source_id = data_source_id_value,
                    error = %error.message,
                    "Managed derived-source background processing stopped"
                );
                error.message
            })
        })
        .map_err(|error| {
            CommandError::internal(format!(
                "Derived-source processing task '{task_id}' was not admitted: {error}"
            ))
        })
}
