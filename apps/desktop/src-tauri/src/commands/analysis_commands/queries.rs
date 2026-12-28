use app_services::analysis as analysis_service;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

#[cfg(feature = "android")]
use super::support::page_request;
use super::support::{run_bound_read, source_request};
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_system_info(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = source_request(state.inner(), &request);
    let state = state.inner().clone();
    let runtime = analysis_service::AnalysisSourceReadRuntime::with_bitlocker_runtime(
        state.bitlocker_runtime().clone(),
    );
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_source_system_info(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &request.data_source_id,
                        &request.result,
                        &runtime,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::system_info(result))
    }
}

#[tauri::command(async)]
pub fn get_kubernetes_cluster_summary(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = super::support::kubernetes_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, source_id)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_source_kubernetes_cluster_summary(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &source_id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::kubernetes_summary(result))
    }
}

#[cfg(feature = "android")]
#[tauri::command(async)]
pub fn get_android_device_info(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = source_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_source_android_device_info(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &request.data_source_id,
                        &request.result,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::android_device(result))
    }
}

#[cfg(feature = "android")]
#[tauri::command(async)]
pub fn get_android_package_summary(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = page_request(state.inner(), &request);
    let state = state.inner().clone();
    let runtime = analysis_service::AnalysisSourceReadRuntime::with_bitlocker_runtime(
        state.bitlocker_runtime().clone(),
    );
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_source_android_package_summary(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &request.source.data_source_id,
                        &request.source.result,
                        request.offset,
                        request.limit,
                        &runtime,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::android_packages(result))
    }
}

#[tauri::command(async)]
pub fn get_evidence_classification_summary(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = source_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_source_evidence_summary(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &request.data_source_id,
                        &request.result,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::classification(result))
    }
}
