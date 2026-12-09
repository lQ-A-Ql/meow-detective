use domain::graph_query::{GraphProvenanceEntry, GraphQuery, GraphQueryResult};
use serde_json::Value;

use crate::{proto::meow::graph::v1 as wire, CommandError};

pub fn query_request(arguments: &Value) -> Result<GraphQuery, CommandError> {
    let mut fields = arguments
        .as_object()
        .cloned()
        .ok_or_else(|| CommandError::invalid_input("graph arguments must be an object"))?;
    if !fields.contains_key("startIds") {
        return Err(CommandError::invalid_input("startIds are required"));
    }
    for (name, default) in [("maxDepth", 3), ("limit", 100), ("edgeLimit", 400)] {
        fields.entry(name).or_insert_with(|| default.into());
    }
    let request: wire::GraphQuery =
        crate::proto_json::from_value("meow.graph.v1.GraphQuery", Value::Object(fields))
            .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    if request.start_ids.len() > 64
        || request.edge_types.len() > 16
        || !(1..=5).contains(&request.max_depth)
        || !(1..=200).contains(&request.limit)
        || !(1..=600).contains(&request.edge_limit)
        || request
            .confidence_floor
            .is_some_and(|value| !(0.0..=1.0).contains(&value))
    {
        return Err(CommandError::invalid_input(
            "graph query exceeds its supported ranges",
        ));
    }
    Ok(super::query(request))
}

pub fn provenance_request(case_id: &str, arguments: &Value) -> Result<String, CommandError> {
    let mut fields = arguments
        .as_object()
        .cloned()
        .ok_or_else(|| CommandError::invalid_input("graph arguments must be an object"))?;
    if fields.contains_key("caseId") {
        return Err(CommandError::invalid_input(
            "graph case is selected by the active session",
        ));
    }
    fields.insert("caseId".into(), case_id.into());
    let request: wire::GetProvenanceChainRequest = crate::proto_json::from_value(
        "meow.graph.v1.GetProvenanceChainRequest",
        Value::Object(fields),
    )
    .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    if request.edge_id.trim().is_empty() || request.edge_id.len() > 256 {
        return Err(CommandError::invalid_input("edgeId is required"));
    }
    Ok(request.edge_id)
}

pub fn query_result(value: GraphQueryResult) -> Result<Value, CommandError> {
    crate::proto_json::to_value(
        "meow.graph.v1.GraphQueryResult",
        &super::query_result(value),
    )
    .map_err(CommandError::from_typed_service_error)
}

pub fn provenance_result(value: Vec<GraphProvenanceEntry>) -> Result<Value, CommandError> {
    crate::proto_json::to_value(
        "meow.graph.v1.GraphProvenanceEntries",
        &wire::GraphProvenanceEntries {
            entries: value.into_iter().map(super::provenance).collect(),
        },
    )
    .map_err(CommandError::from_typed_service_error)
}

pub fn query_schema() -> Value {
    let mut generated = crate::mcp_files::schema(include_str!(
        "../../schema/meow/graph/v1/graph.GraphQuery.schema.json"
    ));
    generated["required"] = serde_json::json!(["startIds"]);
    generated["properties"]["startIds"]["maxItems"] = 64.into();
    generated["properties"]["edgeTypes"]["maxItems"] = 16.into();
    for (name, default, maximum) in [
        ("maxDepth", 3, 5),
        ("limit", 100, 200),
        ("edgeLimit", 400, 600),
    ] {
        generated["properties"][name]["default"] = default.into();
        generated["properties"][name]["minimum"] = 1.into();
        generated["properties"][name]["maximum"] = maximum.into();
    }
    generated["properties"]["confidenceFloor"]["minimum"] = 0.into();
    generated["properties"]["confidenceFloor"]["maximum"] = 1.into();
    generated
}

pub fn query_result_schema() -> Value {
    crate::mcp_files::schema(include_str!(
        "../../schema/meow/graph/v1/graph.GraphQueryResult.schema.json"
    ))
}

pub fn provenance_schema() -> Value {
    let mut generated = crate::mcp_files::schema(include_str!(
        "../../schema/meow/graph/v1/graph.GetProvenanceChainRequest.schema.json"
    ));
    generated["properties"]
        .as_object_mut()
        .expect("generated graph Schema properties")
        .remove("caseId");
    generated["required"] = serde_json::json!(["edgeId"]);
    generated
}

pub fn provenance_result_schema() -> Value {
    crate::mcp_files::schema(include_str!(
        "../../schema/meow/graph/v1/graph.GraphProvenanceEntries.schema.json"
    ))
}
