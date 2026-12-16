use domain::analysis_query::requests::{
    EvtxQuery, PluginFamilyQuery, SourcePageQuery, SourceQuery,
};
use tauri::ipc::Request;
use transport::{analysis::requests, proto::meow::analysis::v1 as wire, CommandError};

use crate::state::require_case;
use crate::state::ActiveCaseSnapshot;
use crate::state::AppState;

pub(super) use crate::commands::command_support::run_bound_case_read_command as run_bound_read;

pub(super) fn case_request(
    state: &AppState,
    request: &Request<'_>,
) -> Result<ActiveCaseSnapshot, CommandError> {
    let request = crate::commands::protobuf::decode::<wire::CaseRequest>(request)?;
    require_case(state, &request.case_id)
}

pub(super) fn source_request(
    state: &AppState,
    request: &Request<'_>,
) -> Result<(ActiveCaseSnapshot, SourceQuery), CommandError> {
    let request = requests::source(crate::commands::protobuf::decode(request)?)?;
    Ok((require_case(state, &request.case_id)?, request))
}

pub(super) fn kubernetes_request(
    state: &AppState,
    request: &Request<'_>,
) -> Result<(ActiveCaseSnapshot, domain::DataSourceId), CommandError> {
    let request = crate::commands::protobuf::decode::<wire::KubernetesSourceRequest>(request)?;
    requests::required(&request.data_source_id, "dataSourceId")?;
    Ok((
        require_case(state, &request.case_id)?,
        domain::DataSourceId(request.data_source_id),
    ))
}

pub(super) fn page_request(
    state: &AppState,
    request: &Request<'_>,
) -> Result<(ActiveCaseSnapshot, SourcePageQuery), CommandError> {
    let request = requests::page(crate::commands::protobuf::decode(request)?)?;
    Ok((require_case(state, &request.source.case_id)?, request))
}

pub(super) fn plugin_request(
    state: &AppState,
    request: &Request<'_>,
) -> Result<(ActiveCaseSnapshot, PluginFamilyQuery), CommandError> {
    let request = requests::plugin(crate::commands::protobuf::decode(request)?)?;
    Ok((require_case(state, &request.page.source.case_id)?, request))
}

pub(super) fn evtx_request(
    state: &AppState,
    request: &Request<'_>,
) -> Result<(ActiveCaseSnapshot, EvtxQuery), CommandError> {
    let request = requests::evtx(crate::commands::protobuf::decode(request)?)?;
    Ok((require_case(state, &request.page.source.case_id)?, request))
}

pub(super) fn set_request(
    state: &AppState,
    request: &Request<'_>,
) -> Result<(ActiveCaseSnapshot, String), CommandError> {
    let request = crate::commands::protobuf::decode::<wire::LinuxEvidenceSetRequest>(request)?;
    requests::required(&request.import_set_id, "importSetId")?;
    Ok((
        require_case(state, &request.case_id)?,
        request.import_set_id,
    ))
}
