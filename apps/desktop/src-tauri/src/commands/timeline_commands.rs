mod rebuild;

use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::{
    proto::meow::timeline::{
        facets::v1 as facets_wire, projection::v1 as projection_wire, v1 as wire,
    },
    CommandError,
};

use super::{command_support::run_bound_case_read_command, protobuf::decode_body};
use crate::state::require_case;
use crate::{events::event_bridge, state::AppState};

#[tauri::command(async)]
pub fn get_timeline_events(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        decode_body::<wire::GetTimelineEventsRequest>(request.body()).and_then(|request| {
            Ok((
                require_case(state.inner(), &request.case_id)?,
                transport::timeline::rows_request(request)?,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, request)) => {
                run_bound_case_read_command(state, active, move |connection, active| {
                    let result =
                        app_services::analysis::query_timeline_filtered_for_case_instrumented(
                            connection,
                            &active.case_root,
                            &active.meta.id,
                            app_services::analysis::TimelineQuery {
                                offset: request.offset,
                                limit: request.limit,
                                time_start: request.time_start.as_deref(),
                                time_end: request.time_end.as_deref(),
                                event_type: request.event_type.as_deref(),
                                cursor: request.cursor.as_deref(),
                            },
                        )
                        .map_err(CommandError::from_typed_service_error)?;
                    event_bridge::emit_performance_report_ready(&app, &result.performance_report);
                    Ok(result.page)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::timeline::rows_response(result))
    }
}

#[tauri::command(async)]
pub fn get_timeline_facets(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        decode_body::<facets_wire::GetTimelineFacetsRequest>(request.body()).and_then(|request| {
            Ok((
                require_case(state.inner(), &request.case_id)?,
                transport::timeline::facets_request(request)?,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, request)) => {
                run_bound_case_read_command(state, active, move |connection, active| {
                    app_services::analysis::get_timeline_facets_for_case(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        request.time_start.as_deref(),
                        request.time_end.as_deref(),
                        request.event_type.as_deref(),
                        request.bucket_count,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::timeline::facets_response(result))
    }
}

#[tauri::command(async)]
pub fn get_timeline_event_by_id(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = decode_body::<wire::GetTimelineEventByIdRequest>(request.body())
        .and_then(transport::timeline::event_request)
        .and_then(|reference| Ok((require_case(state.inner(), reference.case_id())?, reference)));
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, event_ref)) => {
                run_bound_case_read_command(state, active, move |connection, active| {
                    app_services::analysis::get_timeline_event_by_id_for_case(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &event_ref,
                    )
                    .map_err(CommandError::from_typed_service_error)?
                    .ok_or_else(|| CommandError::not_found("Timeline event"))
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::timeline::row_response(result))
    }
}

#[tauri::command(async)]
pub fn get_timeline_projection_status(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        decode_body::<projection_wire::GetTimelineProjectionStatusRequest>(request.body())
            .and_then(|request| require_case(state.inner(), &request.case_id));
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(active) => {
                run_bound_case_read_command(state, active, |connection, active| {
                    app_services::analysis::get_timeline_projection_status(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::timeline::projection_response(result))
    }
}

#[tauri::command(async)]
pub fn rebuild_timeline_projection(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = decode_body::<projection_wire::RebuildTimelineProjectionRequest>(request.body())
        .and_then(|request| {
            if request
                .data_source_id
                .as_ref()
                .is_some_and(|value| value.trim().is_empty())
            {
                return Err(CommandError::invalid_input(
                    "dataSourceId must not be empty",
                ));
            }
            Ok((
                require_case(state.inner(), &request.case_id)?,
                request.data_source_id,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, source)) => rebuild::run(state, active, app, source).await,
            Err(error) => Err(error),
        };
        Response::new(transport::timeline::rebuild_response(result))
    }
}
