use super::{arguments::validate_arguments, McpHostServiceError};
use domain::CaseMeta;
use persistence_sqlite::CaseReadView;
use serde_json::Value;
use std::path::Path;

pub struct McpHostQueryContext<'a> {
    pub(crate) operations: &'a dyn case_operations::Operations,
    pub(crate) connection: CaseReadView<'a>,
    pub(crate) case_root: &'a Path,
    pub(crate) case_meta: &'a CaseMeta,
}

impl<'a> McpHostQueryContext<'a> {
    pub fn case_meta(&self) -> &'a CaseMeta {
        self.case_meta
    }

    pub fn new(
        operations: &'a dyn case_operations::Operations,
        connection: CaseReadView<'a>,
        case_root: &'a Path,
        case_meta: &'a CaseMeta,
    ) -> Result<Self, case_operations::CaseBindingError> {
        case_operations::verify_case_binding(&connection, case_root, &case_meta.id)?;
        Ok(Self {
            operations,
            connection,
            case_root,
            case_meta,
        })
    }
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
            let jobs = context
                .operations
                .jobs(context.connection)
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
            let job = context
                .operations
                .job(context.connection, &domain::JobId(request.job_id))
                .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?
                .ok_or(McpHostServiceError::NotFound)?;
            transport::jobs::snapshot_json(job)
                .map(super::sanitization::job_snapshot)
                .map_err(|error| McpHostServiceError::Invalid(error.message))
        }
        "forensics.get_task" => {
            let request: transport::proto::meow::mcp::v1::HostTaskRequest =
                transport::proto_json::from_value("meow.mcp.v1.HostTaskRequest", arguments.clone())
                    .map_err(|_| McpHostServiceError::InvalidInput)?;
            let task = context
                .operations
                .evidence_task(context.connection, &context.case_meta.id, &request.task_id)
                .map_err(McpHostServiceError::EvidenceTask)?
                .ok_or(McpHostServiceError::NotFound)?;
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
            context
                .operations
                .report_history(context.connection, &context.case_meta.id.0)
                .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?,
        )
        .map_err(McpHostServiceError::from),
        _ => Err(McpHostServiceError::InvalidInput),
    }
}
