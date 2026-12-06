use std::sync::Arc;

use app_services::cluster_service;
use tauri::{AppHandle, State};
use transport::{
    commands::{ImportDataSourceRequest, ImportSourceKindDto},
    dto::StructureRunSubmissionResultDto,
    CommandError,
};

use super::{
    preparation::{
        import_analysis_mode_from_settings, load_import_settings, prepare_import_config,
        validate_import_request,
    },
    structure_queue::{schedule, StructureImportSchedule},
};
use crate::state::AppState;

pub async fn import_data_source(
    state: State<'_, AppState>,
    app: AppHandle,
    request: ImportDataSourceRequest,
) -> Result<StructureRunSubmissionResultDto, CommandError> {
    let app_state = state.inner().clone();
    let app_clone = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let _access = app_state.case_access()?;
        let platform = validate_import_request(&request)?;
        let settings = load_import_settings(&app_state.app_settings_path);
        let guard = app_state
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        let active = guard.as_ref().ok_or_else(CommandError::no_active_case)?;
        let analysis_mode = import_analysis_mode_from_settings(&settings.import_analysis_mode);
        let input_sha256 = domain::structure::canonical_identity_digest(
            "desktop-import-request-v1",
            &(
                &active.meta.id.0,
                &request.source_path,
                request.source_kind,
                request.platform,
                &request.profile,
                analysis_mode,
                settings.max_import_workers,
                settings.max_analysis_workers,
            ),
        )
        .map_err(CommandError::from_service_error)?;
        let connection = app_services::connection::open_existing_case_db(&active.db_path())
            .map_err(app_services::connection::command_error_from_db)?;
        if structure_runtime::structure_import_service::replay_import_job(
            &connection,
            &active.meta.id,
            &request.client_request_key,
            &input_sha256,
        )
        .map_err(CommandError::from_typed_service_error)?
        .is_some()
        {
            return schedule(StructureImportSchedule {
                client_request_key: request.client_request_key,
                input_sha256,
                active,
                sources: Vec::new(),
                evidence_set: None,
                app: Some(app_clone),
                tasks: app_state.task_manager.clone(),
                capabilities: Arc::clone(&app_state.structure_run_capabilities),
                max_import_workers: settings.max_import_workers,
                max_analysis_workers: settings.max_analysis_workers,
                analysis_mode,
            });
        }
        let (sources, evidence_set) = match request.source_kind {
            ImportSourceKindDto::LinuxEvidenceSet => {
                let plan = cluster_service::plan_linux_evidence_set_import(
                    &request.source_path,
                    request.profile.clone(),
                )
                .map_err(CommandError::from_typed_service_error)?;
                let sources = plan
                    .member_import_configs()
                    .map_err(CommandError::from_typed_service_error)?;
                (sources, Some(plan))
            }
            ImportSourceKindDto::Auto => {
                let import_config = prepare_import_config(&request, platform)?;
                (vec![import_config], None)
            }
            ImportSourceKindDto::LocalDisk => {
                let import_config = prepare_import_config(&request, platform)?;
                (vec![import_config], None)
            }
        };
        let client_request_key = request.client_request_key.clone();
        schedule(StructureImportSchedule {
            client_request_key,
            input_sha256,
            active,
            sources,
            evidence_set,
            app: Some(app_clone),
            tasks: app_state.task_manager.clone(),
            capabilities: Arc::clone(&app_state.structure_run_capabilities),
            max_import_workers: settings.max_import_workers,
            max_analysis_workers: settings.max_analysis_workers,
            analysis_mode,
        })
    })
    .await
    .map_err(CommandError::from_join_error)?
}
