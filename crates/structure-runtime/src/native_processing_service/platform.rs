use domain::DataSourcePlatform;

use super::result::WorkOutput;

pub(crate) fn inspect(platform: DataSourcePlatform) -> WorkOutput {
    WorkOutput::new(serde_json::json!({
        "platform": platform.as_storage_str(),
        "detector": "registered-source-platform",
    }))
}
