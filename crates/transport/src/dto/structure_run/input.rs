use serde::{Deserialize, Deserializer, Serialize};

use super::{
    validation::{self, DtoResult},
    wire,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunInputRequestDto {
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub attempt_id: String,
    #[serde(deserialize_with = "ticket")]
    pub ticket_id: String,
}

impl StructureRunInputRequestDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        validation::text(&self.attempt_id, "attemptId")?;
        validate_ticket(&self.ticket_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunInputDto {
    pub run_id: String,
    pub attempt_id: String,
    pub ticket_id: String,
    pub work_key: String,
    pub input_subject_id: String,
    /// Complete BootstrapActivityDefinition, without the private input locator.
    pub definition_json: String,
    /// Complete StructureBootstrapResult; domain validation belongs to the service.
    pub result_json: String,
}

impl StructureRunInputDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        validation::text(&self.attempt_id, "attemptId")?;
        validate_ticket(&self.ticket_id)?;
        validation::text(&self.work_key, "workKey")?;
        validation::text(&self.input_subject_id, "inputSubjectId")?;
        validation::result_json(&self.definition_json, "definitionJson")?;
        validation::result_json(&self.result_json, "resultJson")
    }
}

fn validate_ticket(value: &str) -> DtoResult {
    if value.trim().is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
        return Err(super::StructureRunDtoError::InvalidText("ticketId"));
    }
    Ok(())
}

fn ticket<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = String::deserialize(deserializer)?;
    validate_ticket(&value).map_err(serde::de::Error::custom)?;
    Ok(value)
}

impl<'de> Deserialize<'de> for StructureRunInputDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureRunInputDto",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            run_id: String,
            attempt_id: String,
            ticket_id: String,
            work_key: String,
            input_subject_id: String,
            definition_json: String,
            result_json: String,
        }
        let input = Record::deserialize(deserializer)?;
        input.validate().map_err(serde::de::Error::custom)?;
        Ok(input)
    }
}
