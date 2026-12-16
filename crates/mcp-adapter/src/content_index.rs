use domain::CaseId;
use serde_json::Value;

use super::arguments::required_string;
use super::{McpHostQueryContext, McpHostServiceError};

pub(super) fn get_content_index_coverage(
    context: &McpHostQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let data_source_id = required_string(arguments, "dataSourceId")?;
    let result = app_services::content_index_service::coverage::get_current(
        &context.connection,
        context.case_root,
        &CaseId(context.case_meta.id.0.clone()),
        data_source_id,
    )
    .map_err(McpHostServiceError::ContentIndex)?;
    let response = transport::evidence_tasks::coverage_to_proto(result)
        .map_err(|_| McpHostServiceError::InvalidInput)?;
    transport::proto_json::to_value("meow.content.index.v1.ContentIndexCoverage", &response)
        .map_err(McpHostServiceError::from)
}
