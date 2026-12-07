use domain::analysis_query::requests as model;
use serde_json::Value;

use super::{requests, wire, CommandError};

fn input(case_id: &str, value: &Value, paged: bool) -> Result<Value, CommandError> {
    let mut fields = value
        .as_object()
        .cloned()
        .ok_or_else(|| CommandError::invalid_input("Analysis arguments must be an object"))?;
    fields.insert("caseId".into(), case_id.into());
    if paged {
        fields.entry("limit").or_insert_with(|| 100.into());
    }
    Ok(Value::Object(fields))
}

pub fn source(case_id: &str, value: &Value) -> Result<model::SourceQuery, CommandError> {
    let request = crate::proto_json::from_value::<wire::SourceRequest>(
        "meow.analysis.v1.SourceRequest",
        input(case_id, value, false)?,
    )
    .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    requests::source(request)
}

pub fn page(case_id: &str, value: &Value) -> Result<model::SourcePageQuery, CommandError> {
    let request = crate::proto_json::from_value::<wire::SourcePageRequest>(
        "meow.analysis.v1.SourcePageRequest",
        input(case_id, value, true)?,
    )
    .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    requests::page(request)
}

pub fn evtx(case_id: &str, value: &Value) -> Result<model::EvtxQuery, CommandError> {
    let mut value = input(case_id, value, true)?;
    if let Some(view) = value.get_mut("view") {
        let parsed = match view.as_str() {
            Some("boot") => wire::EvtxEventView::Boot,
            Some("logon") => wire::EvtxEventView::Logon,
            Some("process") => wire::EvtxEventView::Process,
            Some("account") => wire::EvtxEventView::Account,
            Some("application") => wire::EvtxEventView::Application,
            _ => return Err(CommandError::invalid_input("EVTX event view is invalid")),
        };
        *view = (parsed as i32).into();
    }
    let request = crate::proto_json::from_value::<wire::EvtxEventRequest>(
        "meow.analysis.v1.EvtxEventRequest",
        value,
    )
    .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    requests::evtx(request)
}

pub fn plugin(case_id: &str, value: &Value) -> Result<model::PluginFamilyQuery, CommandError> {
    let request = crate::proto_json::from_value::<wire::PluginFamilyRequest>(
        "meow.analysis.v1.PluginFamilyRequest",
        input(case_id, value, true)?,
    )
    .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    requests::plugin(request)
}
