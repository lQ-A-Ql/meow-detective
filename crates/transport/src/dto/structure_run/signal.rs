use serde::{Deserialize, Serialize};

use super::{
    validation::{self, DtoResult},
    wire, StructureRunDtoError,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureRunSignalScopeDto {
    Run,
    Activity {
        #[serde(deserialize_with = "wire::text")]
        work_key: String,
        #[serde(deserialize_with = "wire::text")]
        subject_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_id: Option<String>,
    },
    Target {
        #[serde(deserialize_with = "wire::text")]
        target_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunSignalDto {
    #[serde(deserialize_with = "wire::text")]
    pub case_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub attempt_id: String,
    #[serde(deserialize_with = "wire::attempt_number")]
    pub attempt_number: u32,
    /// The existing persisted run-event sequence, represented exactly.
    #[serde(deserialize_with = "wire::positive_sequence")]
    pub sequence: String,
    pub scope: StructureRunSignalScopeDto,
}

impl StructureRunSignalDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.case_id, "caseId")?;
        validation::text(&self.run_id, "runId")?;
        validation::text(&self.attempt_id, "attemptId")?;
        validation::attempt_number(self.attempt_number)?;
        if validation::decimal(&self.sequence, "sequence")? == 0 {
            return Err(StructureRunDtoError::InvalidEventOrder);
        }
        match &self.scope {
            StructureRunSignalScopeDto::Run => Ok(()),
            StructureRunSignalScopeDto::Target { target_id } => {
                validation::text(target_id, "targetId")
            }
            StructureRunSignalScopeDto::Activity {
                work_key,
                subject_id,
                target_id,
            } => {
                validation::text(work_key, "workKey")?;
                validation::text(subject_id, "subjectId")?;
                validation::optional_text(target_id.as_deref(), "targetId")
            }
        }
    }
}
