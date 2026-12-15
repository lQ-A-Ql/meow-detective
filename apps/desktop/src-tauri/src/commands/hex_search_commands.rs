//! Whole-file hex search commands.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use domain::hex_search::{HexSearchError, HexSearchPhase, HexSearchRequest, HexSearchStatus};
use source_kernel::task_runtime::TaskPriority;
use tauri::State;
use transport::CommandError;

use crate::state::case_access::require_active_case;
use crate::state::hex_search::HexSearchAdmission;
use crate::state::{AppState, TaskScope};

mod worker;
use worker::{run_hex_search, HexSearchJob};

#[tauri::command(async)]
pub fn start_hex_search(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> impl std::future::Future<Output = tauri::ipc::Response> + Send + 'static {
    let decoded = crate::commands::protobuf::decode::<
        transport::proto::meow::preview::hex::v1::StartSearchRequest,
    >(&request)
    .and_then(transport::hex_search::start_request);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(request) => start(state, request).await,
            Err(error) => Err(error),
        };
        tauri::ipc::Response::new(transport::hex_search::start_response(result))
    }
}

async fn start(
    state: AppState,
    request: HexSearchRequest,
) -> Result<HexSearchStatus, CommandError> {
    let pattern = request.normalized_pattern().map_err(invalid_pattern)?;
    let max_matches = request.max_matches();
    let app_state = state;
    let active = require_active_case(&app_state)?;
    if request.file_ref.case_id() != active.case_id {
        return Err(CommandError::invalid_input(
            "fileRef belongs to a different case",
        ));
    }
    let data_source_id = request
        .file_ref
        .source()
        .expect("validated file reference")
        .source_id
        .clone();
    let case_id = active.case_id;
    let file_id = hex_file_id(&request.file_ref)?;
    let status = match app_state.hex_search_jobs().admit(
        &case_id,
        &file_id,
        request.mode,
        &pattern,
        request.file_ref.clone(),
        max_matches,
    ) {
        HexSearchAdmission::Reuse(status) => return Ok(status),
        HexSearchAdmission::Busy => {
            return Err(CommandError::conflict(
                "Another hex search is already running",
            ))
        }
        HexSearchAdmission::Start(status) => status,
        HexSearchAdmission::Replace {
            cancelled_task_id,
            status,
        } => {
            app_state.task_manager().cancel(&cancelled_task_id);
            status
        }
    };
    let task_id = status.task_id.clone();
    let cancel_token = Arc::new(AtomicBool::new(false));
    let scope = TaskScope::data_source(&case_id, &data_source_id, &task_id);
    let worker_state = app_state.clone();
    let job = HexSearchJob {
        case_root: active.case_root,
        case_id: case_id.clone(),
        file_id: file_id.clone(),
        file_ref: request.file_ref.clone(),
        task_id: task_id.clone(),
        pattern,
        max_matches,
        cancel_token: Arc::clone(&cancel_token),
    };
    let registration = app_state.task_manager().spawn_scoped_parallel(
        task_id.clone(),
        scope,
        TaskPriority::Interactive,
        cancel_token,
        move || run_hex_search(worker_state, job),
    );
    if let Err(error) = registration {
        tracing::warn!(error = %error, "Hex search task failed to start");
        mark_failed(&app_state, &case_id, &file_id, &task_id);
        return Err(CommandError::internal("Hex search task failed to start"));
    }
    if app_state
        .hex_search_jobs()
        .registered(&case_id, &file_id, &task_id)
    {
        app_state.task_manager().cancel(&task_id);
    }
    Ok(status)
}

#[tauri::command]
pub fn get_hex_search_status(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> tauri::ipc::Response {
    let result = crate::commands::protobuf::decode::<
        transport::proto::meow::preview::hex::v1::SearchFileRequest,
    >(&request)
    .and_then(transport::hex_search::file_request)
    .and_then(|request| {
        let app_state = state.inner();
        let active = require_active_case(app_state)?;
        let task_manager = Arc::clone(app_state.task_manager());
        Ok(app_state
            .hex_search_jobs()
            .reconcile_reference(&active.case_id, &request, |task_id| {
                task_manager.is_running(task_id)
            }))
    });
    tauri::ipc::Response::new(transport::hex_search::status_response(result))
}

#[tauri::command]
pub fn cancel_hex_search(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> tauri::ipc::Response {
    let result = crate::commands::protobuf::decode::<
        transport::proto::meow::preview::hex::v1::SearchFileRequest,
    >(&request)
    .and_then(transport::hex_search::file_request)
    .and_then(|request| {
        let app_state = state.inner();
        let active = require_active_case(app_state)?;
        let Some(current) = app_state
            .hex_search_jobs()
            .get_reference(&active.case_id, &request)
        else {
            return Ok(false);
        };
        let file_id = hex_file_id(&request)?;
        let requested =
            app_state
                .hex_search_jobs()
                .request_cancel(&active.case_id, &file_id, &current.task_id);
        if requested {
            app_state.task_manager().cancel(&current.task_id);
        }
        Ok(requested)
    });
    tauri::ipc::Response::new(transport::hex_search::cancel_response(result))
}

fn invalid_pattern(_error: HexSearchError) -> CommandError {
    let mut error = CommandError::invalid_input("Search pattern is invalid");
    error.code = "invalid_pattern".to_string();
    error
}

fn hex_file_id(reference: &domain::evidence_lineage::EvidenceRef) -> Result<String, CommandError> {
    let source = reference
        .source()
        .ok_or_else(|| CommandError::invalid_input("fileRef must identify a file"))?;
    let local = reference
        .local_id()
        .ok_or_else(|| CommandError::invalid_input("fileRef must identify a file"))?;
    Ok(domain::GlobalFileId::new(
        domain::DataSourceId(source.source_id.clone()),
        domain::FileEntryId(local.into()),
    )
    .encode()
    .0)
}

fn mark_failed(app_state: &AppState, case_id: &str, file_id: &str, task_id: &str) {
    app_state
        .hex_search_jobs()
        .update_if_current(case_id, file_id, task_id, |status| {
            status.phase = HexSearchPhase::Failed;
            status.error = Some("hex_search_failed".to_string());
        });
}
