use super::{arguments::validate_arguments, McpHostServiceError};
use domain::CaseMeta;
use persistence_sqlite::CaseReadView;
use serde_json::Value;
use std::path::Path;

pub struct McpHostQueryContext<'a> {
    pub connection: CaseReadView<'a>,
    pub case_root: &'a Path,
    pub case_meta: &'a CaseMeta,
}

pub fn execute_tool(
    context: McpHostQueryContext<'_>,
    name: &str,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    validate_arguments(name, arguments)?;
    match name {
        "forensics.get_timeline_events"
        | "forensics.get_timeline_event"
        | "forensics.get_timeline_facets" => super::timeline::execute(&context, name, arguments),
        "forensics.get_current_case" => Ok(super::current_case::get_current_case(&context)),
        "forensics.list_jobs" => {
            let jobs = app_services::job_service::get_jobs_from_db(&context.connection)
                .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
            jobs.into_iter()
                .map(|job| {
                    transport::jobs::snapshot_json(job)
                        .map(super::sanitization::job_snapshot)
                        .map_err(|error| McpHostServiceError::Invalid(error.message))
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array)
        }
        "forensics.get_job" => {
            let request: transport::proto::meow::mcp::v1::HostJobRequest =
                transport::proto_json::from_value("meow.mcp.v1.HostJobRequest", arguments.clone())
                    .map_err(|_| McpHostServiceError::InvalidInput)?;
            let job = app_services::job_service::get_job_from_db(
                &context.connection,
                &domain::JobId(request.job_id),
            )
            .map_err(|error| match error {
                app_services::job_service::JobServiceError::NotFound(_) => {
                    McpHostServiceError::NotFound
                }
                other => McpHostServiceError::Invalid(other.to_string()),
            })?;
            transport::jobs::snapshot_json(job)
                .map(super::sanitization::job_snapshot)
                .map_err(|error| McpHostServiceError::Invalid(error.message))
        }
        "forensics.get_task" => {
            let request: transport::proto::meow::mcp::v1::HostTaskRequest =
                transport::proto_json::from_value("meow.mcp.v1.HostTaskRequest", arguments.clone())
                    .map_err(|_| McpHostServiceError::InvalidInput)?;
            let task = app_services::evidence_tasks::get(
                &context.connection,
                &context.case_meta.id,
                &request.task_id,
            )
            .map_err(|error| match error {
                app_services::evidence_tasks::EvidenceTaskError::NotFound => {
                    McpHostServiceError::NotFound
                }
                error => McpHostServiceError::EvidenceTask(Box::new(error)),
            })?;
            let message = transport::evidence_tasks::task_to_proto(task)
                .map_err(|error| McpHostServiceError::Invalid(error.message))?;
            transport::proto_json::to_value("meow.tasks.v1.EvidenceTask", &message)
                .map_err(McpHostServiceError::from)
        }
        "forensics.list_data_sources" => super::data_sources::list_data_sources(&context),
        "forensics.get_data_source" => super::data_sources::get_data_source(&context, arguments),
        "forensics.list_plugin_modules" => {
            super::plugin_modules::list_plugin_modules(&context, arguments)
        }
        "forensics.get_plugin_module" => {
            super::plugin_modules::get_plugin_module(&context, arguments)
        }
        "forensics.search_files" => super::search::execute_search_tool(&context, arguments),
        "forensics.get_content_index_coverage" => {
            super::content_index::get_content_index_coverage(&context, arguments)
        }
        "forensics.list_report_templates" => Ok(
            serde_json::json!([{ "id": "report-summary", "name": "结构化摘要", "formats": ["html", "csv", "json", "markdown"] }]),
        ),
        "forensics.get_report_history" => serde_json::to_value(
            app_services::report::get_report_history(&context.connection, &context.case_meta.id.0)
                .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?,
        )
        .map_err(McpHostServiceError::from),
        _ => Err(McpHostServiceError::InvalidInput),
    }
}
