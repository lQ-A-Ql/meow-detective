use serde_json::Value;
use transport::proto::meow::timeline::{facets::v1 as facets_wire, v1 as wire};

use super::{arguments::active_case_arguments, McpHostQueryContext, McpHostServiceError};

pub(super) fn execute(
    context: &McpHostQueryContext<'_>,
    name: &str,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    match name {
        "forensics.get_timeline_events" => events(context, arguments),
        "forensics.get_timeline_event" => event(context, arguments),
        "forensics.get_timeline_facets" => facets(context, arguments),
        _ => Err(McpHostServiceError::InvalidInput),
    }
}

fn events(
    context: &McpHostQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let input = active_case_arguments(&context.case_meta.id.0, arguments)?;
    let request: wire::GetTimelineEventsRequest =
        transport::proto_json::from_value("meow.timeline.v1.GetTimelineEventsRequest", input)
            .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let request = transport::timeline::rows_request(request)
        .map_err(|error| McpHostServiceError::Invalid(error.message))?;
    let page = app_services::timeline_service::query_timeline_filtered_for_case(
        &context.connection,
        context.case_root,
        &context.case_meta.id,
        app_services::timeline_service::TimelineQuery {
            offset: request.offset,
            limit: request.limit,
            time_start: request.time_start.as_deref(),
            time_end: request.time_end.as_deref(),
            event_type: request.event_type.as_deref(),
            cursor: request.cursor.as_deref(),
        },
    )
    .map_err(McpHostServiceError::Timeline)?;
    let value = transport::timeline::page(page)
        .map_err(|error| McpHostServiceError::Invalid(error.message))?;
    transport::proto_json::to_value("meow.timeline.v1.TimelinePage", &value)
        .map_err(McpHostServiceError::from)
}

fn event(
    context: &McpHostQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let request: wire::GetTimelineEventByIdRequest = transport::proto_json::from_value(
        "meow.timeline.v1.GetTimelineEventByIdRequest",
        arguments.clone(),
    )
    .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let reference = transport::timeline::event_request(request)
        .map_err(|error| McpHostServiceError::Invalid(error.message))?;
    let event_id = reference
        .local_id()
        .expect("timeline evidence has an event ID");
    let event = app_services::timeline_service::get_timeline_event_by_id_for_case(
        &context.connection,
        context.case_root,
        &context.case_meta.id,
        &reference,
    )
    .map_err(|source| McpHostServiceError::TimelineRead {
        event_id: event_id.into(),
        source,
    })?
    .ok_or_else(|| McpHostServiceError::NotFoundDetail(format!("timeline event {event_id}")))?;
    let value = transport::timeline::row(event)
        .map_err(|error| McpHostServiceError::Invalid(error.message))?;
    transport::proto_json::to_value("meow.timeline.v1.TimelineEvent", &value)
        .map_err(McpHostServiceError::from)
}

fn facets(
    context: &McpHostQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let input = active_case_arguments(&context.case_meta.id.0, arguments)?;
    let request: facets_wire::GetTimelineFacetsRequest = transport::proto_json::from_value(
        "meow.timeline.facets.v1.GetTimelineFacetsRequest",
        input,
    )
    .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let request = transport::timeline::facets_request(request)
        .map_err(|error| McpHostServiceError::Invalid(error.message))?;
    let value = app_services::timeline_service::get_timeline_facets_for_case(
        &context.connection,
        context.case_root,
        &context.case_meta.id,
        request.time_start.as_deref(),
        request.time_end.as_deref(),
        request.event_type.as_deref(),
        request.bucket_count,
    )
    .map_err(McpHostServiceError::Timeline)?;
    transport::proto_json::to_value(
        "meow.timeline.facets.v1.TimelineFacets",
        &transport::timeline::facets(value),
    )
    .map_err(McpHostServiceError::from)
}
