use serde_json::Value;

use crate::mcp_files::schema;

pub fn request_schema(name: &str) -> Option<Value> {
    let document = match name {
        "forensics.get_job" | "forensics.cancel_job" => {
            include_str!("../../schema/meow/mcp/v1/operations.HostJobRequest.schema.json")
        }
        "forensics.get_task" => {
            include_str!("../../schema/meow/mcp/v1/operations.HostTaskRequest.schema.json")
        }
        "forensics.start_content_index" => {
            include_str!("../../schema/meow/mcp/v1/operations.StartContentIndexRequest.schema.json")
        }
        "forensics.start_report_export" => {
            include_str!("../../schema/meow/mcp/v1/operations.StartReportExportRequest.schema.json")
        }
        "forensics.list_files" => {
            include_str!("../../schema/meow/mcp/v1/operations.HostListFilesRequest.schema.json")
        }
        _ => return None,
    };
    let mut generated = schema(document);
    generated["required"] = serde_json::json!(match name {
        "forensics.get_job" | "forensics.cancel_job" => vec!["jobId"],
        "forensics.get_task" => vec!["taskId"],
        "forensics.start_content_index" | "forensics.list_files" => vec!["dataSourceId"],
        "forensics.start_report_export" => vec!["templateId", "format"],
        _ => unreachable!(),
    });
    Some(generated)
}

pub fn metrics_schema() -> Value {
    schema(include_str!(
        "../../schema/meow/mcp/v1/management.HostMetrics.schema.json"
    ))
}

pub fn job_schema() -> Value {
    schema(include_str!(
        "../../schema/meow/jobs/v1/jobs.JobSnapshot.schema.json"
    ))
}
