use domain::analysis_query::{requests as model, EvtxEventViewDto};

use super::{wire, CommandError};

pub fn source(value: wire::SourceRequest) -> Result<model::SourceQuery, CommandError> {
    required(&value.case_id, "caseId")?;
    required(&value.data_source_id, "dataSourceId")?;
    let result = value
        .result
        .ok_or_else(|| CommandError::invalid_input("analysis result is required"))?;
    Ok(model::SourceQuery {
        case_id: value.case_id,
        data_source_id: domain::DataSourceId(value.data_source_id),
        result: crate::receipt_reference::from_proto(result)?,
    })
}

pub fn page(value: wire::SourcePageRequest) -> Result<model::SourcePageQuery, CommandError> {
    limit(value.limit)?;
    Ok(model::SourcePageQuery {
        source: source(wire::SourceRequest {
            case_id: value.case_id,
            data_source_id: value.data_source_id,
            result: value.result,
        })?,
        offset: value.offset,
        limit: value.limit,
    })
}

pub fn plugin(value: wire::PluginFamilyRequest) -> Result<model::PluginFamilyQuery, CommandError> {
    required(&value.plugin_id, "pluginId")?;
    required(&value.family, "family")?;
    Ok(model::PluginFamilyQuery {
        page: page(wire::SourcePageRequest {
            case_id: value.case_id,
            data_source_id: value.data_source_id,
            offset: value.offset,
            limit: value.limit,
            result: value.result,
        })?,
        plugin_id: value.plugin_id,
        family: value.family,
    })
}

pub fn plugin_run(value: wire::PluginRunRequest) -> Result<model::PluginRunRequest, CommandError> {
    required(&value.client_request_key, "clientRequestKey")?;
    let capture = value
        .capture
        .ok_or_else(|| CommandError::invalid_input("capture is required"))?;
    let capture = crate::binding::capture_from_proto(&capture)
        .map_err(|_| CommandError::invalid_input("capture is invalid"))?;
    Ok(model::PluginRunRequest {
        capture,
        client_request_key: value.client_request_key,
    })
}

pub fn evtx(value: wire::EvtxEventRequest) -> Result<model::EvtxQuery, CommandError> {
    let view = value
        .view
        .map(|value| match wire::EvtxEventView::try_from(value) {
            Ok(wire::EvtxEventView::Boot) => Ok(EvtxEventViewDto::Boot),
            Ok(wire::EvtxEventView::Logon) => Ok(EvtxEventViewDto::Logon),
            Ok(wire::EvtxEventView::Process) => Ok(EvtxEventViewDto::Process),
            Ok(wire::EvtxEventView::Account) => Ok(EvtxEventViewDto::Account),
            Ok(wire::EvtxEventView::Application) => Ok(EvtxEventViewDto::Application),
            _ => Err(CommandError::invalid_input("EVTX event view is invalid")),
        })
        .transpose()?;
    Ok(model::EvtxQuery {
        page: page(wire::SourcePageRequest {
            case_id: value.case_id,
            data_source_id: value.data_source_id,
            offset: value.offset,
            limit: value.limit,
            result: value.result,
        })?,
        view,
    })
}

pub fn limit(limit: u32) -> Result<(), CommandError> {
    if !(1..=500).contains(&limit) {
        return Err(CommandError::invalid_input(
            "Page limit must be between 1 and 500",
        ));
    }
    Ok(())
}

pub fn required(value: &str, field: &str) -> Result<(), CommandError> {
    if value.trim().is_empty() {
        return Err(CommandError::invalid_input(format!("{field} is required")));
    }
    Ok(())
}
