use serde::{Deserialize, Deserializer, Serialize};

use super::{
    validation::{self, DtoResult},
    wire, StructureActivityStateDto, StructureRunDtoError,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureActivityDto {
    pub work_key: String,
    pub attempt_id: String,
    pub target_id: String,
    pub state: StructureActivityStateDto,
    pub dependencies: Vec<String>,
    pub input_capability_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_json: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_receipt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_json: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_json: Option<String>,
}

impl StructureActivityDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.work_key, "workKey")?;
        validation::text(&self.attempt_id, "attemptId")?;
        validation::text(&self.target_id, "targetId")?;
        validation::identifiers(&self.dependencies, "dependencies")?;
        validation::identifiers(&self.input_capability_ids, "inputCapabilityIds")?;
        validation::optional_json(self.plan_json.as_deref(), "planJson")?;
        validation::optional_text(self.output_receipt.as_deref(), "outputReceipt")?;
        validation::optional_json(self.result_json.as_deref(), "resultJson")?;
        validation::optional_json(self.error_json.as_deref(), "errorJson")?;
        use StructureActivityStateDto as State;
        if !matches!(
            (self.state, &self.output_receipt, &self.error_json),
            (
                State::Pending | State::Ready | State::Admitted | State::Running,
                None,
                None
            ) | (State::Succeeded, Some(_), None)
                | (
                    State::Failed | State::Blocked | State::Cancelled,
                    None,
                    Some(_)
                )
        ) {
            return Err(StructureRunDtoError::InvalidActivityOutcome);
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for StructureActivityDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureActivityDto",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            work_key: String,
            attempt_id: String,
            target_id: String,
            state: StructureActivityStateDto,
            dependencies: Vec<String>,
            input_capability_ids: Vec<String>,
            plan_json: Option<String>,
            output_receipt: Option<String>,
            result_json: Option<String>,
            error_json: Option<String>,
        }
        let activity = Record::deserialize(deserializer)?;
        activity.validate().map_err(serde::de::Error::custom)?;
        Ok(activity)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureActivityPageDto {
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub attempt_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub query_version: String,
    #[serde(deserialize_with = "wire::decimal")]
    pub event_sequence: String,
    #[serde(deserialize_with = "wire::entries")]
    pub entries: Vec<StructureActivityDto>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "wire::cursor"
    )]
    pub next_cursor: Option<String>,
}

impl StructureActivityPageDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        validation::text(&self.attempt_id, "attemptId")?;
        validation::text(&self.query_version, "queryVersion")?;
        validation::decimal(&self.event_sequence, "eventSequence")?;
        validation::page_len(self.entries.len())?;
        for entry in &self.entries {
            entry.validate()?;
        }
        validation::cursor(self.next_cursor.as_deref())
    }
}
