use serde_json::Value;
use transport::analysis::mcp as requests;

use super::arguments::validate_arguments;
use super::{McpHostQueryContext, McpHostServiceError};
use analysis_core::analysis_service::AnalysisSourceReadRuntime;
mod case;
mod report;
pub use report::read_analysis_report;

use case::{case_overview, correlation_snapshot, provenance_chain, query_graph};

pub struct McpHostAnalysisQueryContext<'a> {
    pub query: McpHostQueryContext<'a>,
    pub runtime: &'a AnalysisSourceReadRuntime,
}

pub fn execute_analysis_tool(
    context: McpHostAnalysisQueryContext<'_>,
    name: &str,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    validate_arguments(name, arguments)?;
    match name {
        "forensics.get_analysis_system_info"
        | "forensics.get_evidence_classification_summary"
        | "forensics.get_file_classification_board"
        | "forensics.get_registry_summary"
        | "forensics.get_registry_structured_summary"
        | "forensics.get_browser_history_summary"
        | "forensics.get_email_summary"
        | "forensics.get_event_log_events"
        | "forensics.get_linux_artifact_summary"
        | "forensics.list_linux_services"
        | "forensics.list_docker_containers"
        | "forensics.list_docker_images"
        | "forensics.get_android_device_info"
        | "forensics.get_android_package_summary"
        | "forensics.get_plugin_family_entries" => execute_source_tool(&context, name, arguments)
            .map_err(|error| add_source_context(arguments, error)),
        "forensics.get_case_overview" => case_overview(&context),
        "forensics.get_correlation_snapshot" => correlation_snapshot(&context, arguments),
        "forensics.query_graph" => query_graph(&context, arguments),
        "forensics.get_provenance_chain" => provenance_chain(&context, arguments),
        _ => Err(McpHostServiceError::InvalidInput),
    }
}

fn execute_source_tool(
    context: &McpHostAnalysisQueryContext<'_>,
    name: &str,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    if name == "forensics.get_file_classification_board" {
        return classification_board(context, arguments);
    }
    match name {
        "forensics.get_analysis_system_info"
        | "forensics.get_evidence_classification_summary"
        | "forensics.get_registry_structured_summary" => {
            execute_summary_tool(context, name, arguments)
        }
        "forensics.get_registry_summary"
        | "forensics.get_browser_history_summary"
        | "forensics.get_email_summary"
        | "forensics.get_event_log_events"
        | "forensics.get_linux_artifact_summary"
        | "forensics.list_linux_services"
        | "forensics.list_docker_containers"
        | "forensics.list_docker_images" => execute_paged_tool(context, name, arguments),
        "forensics.get_android_device_info"
        | "forensics.get_android_package_summary"
        | "forensics.get_plugin_family_entries" => {
            execute_source_detail_tool(context, name, arguments)
        }
        _ => Err(McpHostServiceError::InvalidInput),
    }
}

fn current_receipt(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Option<domain::evidence_lineage::ReceiptRef>, McpHostServiceError> {
    if arguments.get("result").is_some() {
        return Ok(None);
    }
    let source_id = super::arguments::required_string(arguments, "dataSourceId")?;
    analysis_core::analysis_service::current_artifacts_receipt(
        &context.query.connection,
        &context.query.case_meta.id,
        &domain::DataSourceId(source_id.to_owned()),
    )
    .map(Some)
    .map_err(analysis_error)
}

fn classification_board(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let request: transport::proto::meow::analysis::classification::v1::GetFileClassificationBoardRequest =
        transport::proto_json::from_value(
            "meow.analysis.classification.v1.GetFileClassificationBoardRequest", arguments.clone(),
        ).map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let (_, source_id, sample_size) = transport::classification::request(request)
        .map_err(|_| McpHostServiceError::InvalidInput)?;
    let board = analysis_core::analysis_service::get_file_classification_board(
        &context.query.connection,
        context.query.case_root,
        &context.query.case_meta.id,
        &source_id,
        sample_size,
        context.runtime,
    )
    .map_err(analysis_error)?;
    let board = transport::classification::board(board)
        .map_err(|error| McpHostServiceError::Invalid(error.message))?;
    transport::proto_json::to_value(
        "meow.analysis.classification.v1.FileClassificationBoard",
        &board,
    )
    .map_err(McpHostServiceError::from)
}

fn execute_summary_tool(
    context: &McpHostAnalysisQueryContext<'_>,
    name: &str,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    match name {
        "forensics.get_analysis_system_info" => source_system_info(context, arguments),
        "forensics.get_evidence_classification_summary" => {
            source_evidence_summary(context, arguments)
        }
        "forensics.get_registry_structured_summary" => {
            registry_structured_summary(context, arguments)
        }
        _ => Err(McpHostServiceError::InvalidInput),
    }
}

fn source_system_info(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::source(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    to_value(analysis_core::analysis_service::get_source_system_info(
        &context.query.connection,
        context.query.case_root,
        &context.query.case_meta.id,
        &request.data_source_id,
        &request.result,
        context.runtime,
    ))
}

fn source_evidence_summary(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::source(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    to_value(
        analysis_core::analysis_service::get_source_evidence_summary(
            &context.query.connection,
            context.query.case_root,
            &context.query.case_meta.id,
            &request.data_source_id,
            &request.result,
        ),
    )
}

fn registry_structured_summary(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::source(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    to_value(
        analysis_core::analysis_service::get_source_registry_structured_summary(
            &context.query.connection,
            context.query.case_root,
            &context.query.case_meta.id,
            &request.data_source_id,
            &request.result,
        ),
    )
}

fn execute_paged_tool(
    context: &McpHostAnalysisQueryContext<'_>,
    name: &str,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    match name {
        "forensics.get_registry_summary" => registry_summary(context, arguments),
        "forensics.get_browser_history_summary" => browser_summary(context, arguments),
        "forensics.get_email_summary" => email_summary(context, arguments),
        "forensics.get_event_log_events" => event_log_events(context, arguments),
        "forensics.get_linux_artifact_summary" => linux_summary(context, arguments),
        "forensics.list_linux_services"
        | "forensics.list_docker_containers"
        | "forensics.list_docker_images" => linux_system_config(context, name, arguments),
        _ => Err(McpHostServiceError::InvalidInput),
    }
}

fn registry_summary(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::page(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    to_value(
        analysis_core::analysis_service::get_source_registry_summary(
            &context.query.connection,
            context.query.case_root,
            &context.query.case_meta.id,
            &request.source.data_source_id,
            &request.source.result,
            request.offset,
            request.limit,
        ),
    )
}

fn browser_summary(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::page(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    to_value(analysis_core::analysis_service::get_source_browser_summary(
        &context.query.connection,
        context.query.case_root,
        &context.query.case_meta.id,
        &request.source.data_source_id,
        &request.source.result,
        request.offset,
        request.limit,
    ))
}

fn email_summary(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::page(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    to_value(analysis_core::analysis_service::get_source_email_summary(
        &context.query.connection,
        context.query.case_root,
        &context.query.case_meta.id,
        &request.source.data_source_id,
        &request.source.result,
        request.offset,
        request.limit,
    ))
}

fn event_log_events(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::evtx(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    to_value(analysis_core::analysis_service::get_source_evtx_summary(
        &context.query.connection,
        context.query.case_root,
        &context.query.case_meta.id,
        &request.page.source.data_source_id,
        &request.page.source.result,
        request.view,
        request.page.offset,
        request.page.limit,
    ))
}

fn linux_summary(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::page(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    to_value(analysis_core::analysis_service::get_source_linux_summary(
        &context.query.connection,
        context.query.case_root,
        &context.query.case_meta.id,
        &request.source.data_source_id,
        &request.source.result,
        request.offset,
        request.limit,
    ))
}

fn linux_system_config(
    context: &McpHostAnalysisQueryContext<'_>,
    name: &str,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::page(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    let config_kind = match name {
        "forensics.list_linux_services" => "systemdServiceUnit",
        "forensics.list_docker_containers" => "dockerContainer",
        "forensics.list_docker_images" => "dockerImage",
        _ => unreachable!(),
    };
    to_value(
        analysis_core::analysis_service::get_source_linux_system_config_page(
            &context.query.connection,
            context.query.case_root,
            &context.query.case_meta.id,
            &request.source.data_source_id,
            &request.source.result,
            config_kind,
            request.offset,
            request.limit,
        ),
    )
}

fn execute_source_detail_tool(
    context: &McpHostAnalysisQueryContext<'_>,
    name: &str,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    match name {
        "forensics.get_android_device_info" => android_device_info(context, arguments),
        "forensics.get_android_package_summary" => android_package_summary(context, arguments),
        "forensics.get_plugin_family_entries" => plugin_family_entries(context, arguments),
        _ => Err(McpHostServiceError::InvalidInput),
    }
}

fn android_device_info(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::source(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    to_value(
        analysis_core::analysis_service::get_source_android_device_info(
            &context.query.connection,
            context.query.case_root,
            &context.query.case_meta.id,
            &request.data_source_id,
            &request.result,
        ),
    )
}

fn android_package_summary(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::page(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    to_value(
        analysis_core::analysis_service::get_source_android_package_summary(
            &context.query.connection,
            context.query.case_root,
            &context.query.case_meta.id,
            &request.source.data_source_id,
            &request.source.result,
            request.offset,
            request.limit,
            context.runtime,
        ),
    )
}

fn plugin_family_entries(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let current = current_receipt(context, arguments)?;
    let request = requests::plugin(&context.query.case_meta.id.0, arguments, current.as_ref())
        .map_err(request_error)?;
    to_value(
        analysis_core::analysis_service::get_source_plugin_family_entries(
            &context.query.connection,
            context.query.case_root,
            &context.query.case_meta.id,
            &request.page.source.data_source_id,
            &request.page.source.result,
            &request.plugin_id,
            &request.family,
            request.page.offset,
            request.page.limit,
        ),
    )
}

fn request_error(error: transport::CommandError) -> McpHostServiceError {
    McpHostServiceError::Invalid(error.message)
}

fn to_value<T: serde::Serialize>(
    result: Result<T, analysis_core::analysis_service::AnalysisServiceError>,
) -> Result<Value, McpHostServiceError> {
    let value = result.map_err(analysis_error)?;
    serde_json::to_value(value).map_err(McpHostServiceError::from)
}

fn analysis_error(
    error: analysis_core::analysis_service::AnalysisServiceError,
) -> McpHostServiceError {
    use analysis_core::analysis_service::AnalysisServiceError;
    match error {
        AnalysisServiceError::Unsupported(message) => {
            McpHostServiceError::UnsupportedPlatform(message)
        }
        AnalysisServiceError::NotFound(kind, id) => {
            McpHostServiceError::NotFoundDetail(format!("{kind} {id}"))
        }
        AnalysisServiceError::InvalidInput(message) => McpHostServiceError::Invalid(message),
        error => McpHostServiceError::Analysis(error),
    }
}

fn add_source_context(arguments: &Value, error: McpHostServiceError) -> McpHostServiceError {
    let Some(source_id) = arguments
        .get("dataSourceId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    else {
        return error;
    };
    if matches!(
        &error,
        McpHostServiceError::Invalid(_) | McpHostServiceError::InvalidInput
    ) || error.to_string().contains(source_id)
    {
        return error;
    }
    McpHostServiceError::SourceRead {
        data_source_id: source_id.to_string(),
        source: Box::new(error),
    }
}

#[cfg(test)]
#[path = "../tests/unit/analysis.rs"]
mod tests;
