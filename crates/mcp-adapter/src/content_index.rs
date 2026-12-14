use domain::CaseId;
use serde_json::Value;

use super::arguments::required_string;
use super::{McpHostQueryContext, McpHostServiceError};

pub(super) fn get_content_index_coverage(
    context: &McpHostQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let data_source_id = required_string(arguments, "dataSourceId")?;
    let revision = persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
        context.connection,
    )
    .current(&context.case_meta.id.0, data_source_id)
    .map_err(|error| McpHostServiceError::ContentIndex(error.into()))?
    .0;
    let result = app_services::content_index_service::coverage::get(
        context.connection,
        context.case_root,
        &CaseId(context.case_meta.id.0.clone()),
        &revision,
    )
    .map_err(McpHostServiceError::ContentIndex)?;
    let response = transport::evidence_tasks::coverage_to_proto(result)
        .map_err(|_| McpHostServiceError::InvalidInput)?;
    transport::proto_json::to_value("meow.content.index.v1.ContentIndexCoverage", &response)
        .map_err(McpHostServiceError::from)
}
