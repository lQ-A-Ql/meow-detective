use domain::analysis_query::PluginModuleDto;
use domain::source_query::DataSourceSummary;
use serde_json::{json, Value};

pub(super) fn source_summary(
    source: DataSourceSummary,
) -> Result<Value, super::McpHostServiceError> {
    let mut message = transport::sources::source_summary(source);
    message.source_path.clear();
    message.canonical_path = None;
    message.source_db_rel_path = None;
    message.index_rel_path = None;
    message.staging_rel_path = None;
    message.last_error = None;
    message.warnings.clear();
    Ok(transport::proto_json::to_value(
        "meow.sources.v1.DataSourceSummary",
        &message,
    )?)
}

pub(super) fn plugin_summary(module: PluginModuleDto) -> Value {
    json!({
        "pluginId": module.plugin_id, "displayName": module.display_name,
        "pluginVersion": module.plugin_version, "evidencePlatform": module.evidence_platform,
        "families": module.families, "totalCount": module.total_count,
        "warningCount": module.warnings.len(),
    })
}

pub(super) fn job_snapshot(mut snapshot: Value) -> Value {
    if let Some(object) = snapshot.as_object_mut() {
        for field in ["scope", "detail"] {
            let Some(value) = object.get_mut(field) else {
                continue;
            };
            let Some(text) = value.as_str() else {
                continue;
            };
            if contains_host_path(text) {
                *value = Value::String("任务详情包含受保护路径".into());
            }
        }
    }
    snapshot
}

fn contains_host_path(text: &str) -> bool {
    text.contains(":\\")
        || text.contains(":/")
        || text.contains("\\\\")
        || text.split_whitespace().any(|part| part.starts_with('/'))
}

#[cfg(test)]
#[path = "../../tests/unit/mcp_host_service/sanitization.rs"]
mod tests;
