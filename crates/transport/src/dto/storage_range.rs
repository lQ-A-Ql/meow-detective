use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageRangePlanRequestDto {
    pub source_id: String,
    /// Decimal u64 text; IPC must never convert this value through a float.
    pub start: String,
    pub length: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageRangePlanDto {
    pub source_id: String,
    pub source_revision: String,
    /// Complete serialized ReadOperationPlan, retained as text for u64 precision.
    pub plan_json: String,
}
