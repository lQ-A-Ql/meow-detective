use serde::{Deserialize, Serialize};

use super::{
    validation::{self, DtoResult},
    wire, StructureRunStateDto,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunSummaryDto {
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub attempt_id: String,
    pub state: StructureRunStateDto,
    #[serde(deserialize_with = "wire::attempt_number")]
    pub attempt_number: u32,
    #[serde(deserialize_with = "wire::decimal")]
    pub event_sequence: String,
    #[serde(deserialize_with = "wire::text")]
    pub query_version: String,
    #[serde(deserialize_with = "wire::decimal")]
    pub target_count: String,
    #[serde(deserialize_with = "wire::decimal")]
    pub activity_count: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "wire::optional_json"
    )]
    pub coverage_json: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "wire::optional_json"
    )]
    pub plan_json: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "wire::optional_json"
    )]
    pub result_json: Option<String>,
}

impl StructureRunSummaryDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        validation::text(&self.attempt_id, "attemptId")?;
        validation::attempt_number(self.attempt_number)?;
        validation::decimal(&self.event_sequence, "eventSequence")?;
        validation::text(&self.query_version, "queryVersion")?;
        validation::decimal(&self.target_count, "targetCount")?;
        validation::decimal(&self.activity_count, "activityCount")?;
        validation::optional_json(self.coverage_json.as_deref(), "coverageJson")?;
        validation::optional_json(self.plan_json.as_deref(), "planJson")?;
        validation::optional_json(self.result_json.as_deref(), "resultJson")
    }
}
