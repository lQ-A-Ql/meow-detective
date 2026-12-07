use serde_json::Value;

pub fn events_request_schema() -> Value {
    let mut schema = crate::mcp_files::schema(include_str!(
        "../../schema/meow/timeline/v1/timeline.GetTimelineEventsRequest.schema.json"
    ));
    schema["required"] = serde_json::json!(["caseId"]);
    schema
}

pub fn event_request_schema() -> Value {
    let mut schema = crate::mcp_files::schema(include_str!(
        "../../schema/meow/timeline/v1/timeline.GetTimelineEventByIdRequest.schema.json"
    ));
    schema["required"] = serde_json::json!(["eventRef"]);
    schema
}

pub fn facets_request_schema() -> Value {
    let mut schema = crate::mcp_files::schema(include_str!(
        "../../schema/meow/timeline/facets/v1/facets.GetTimelineFacetsRequest.schema.json"
    ));
    schema["required"] = serde_json::json!(["caseId"]);
    schema
}

pub fn page_schema() -> Value {
    crate::mcp_files::schema(include_str!(
        "../../schema/meow/timeline/v1/timeline.TimelinePage.schema.json"
    ))
}

pub fn event_schema() -> Value {
    crate::mcp_files::schema(include_str!(
        "../../schema/meow/timeline/v1/timeline.TimelineEvent.schema.json"
    ))
}

pub fn facets_schema() -> Value {
    crate::mcp_files::schema(include_str!(
        "../../schema/meow/timeline/facets/v1/facets.TimelineFacets.schema.json"
    ))
}
