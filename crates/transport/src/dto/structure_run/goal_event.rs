use serde::{Deserialize, Deserializer, Serialize};

use super::{
    validation::{self, DtoResult},
    StructureGoalDiagnosticDto, StructureGoalResultDto, StructureTargetStatusDto,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureGoalMetadataDto {
    pub consumer_id: String,
    pub goal: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    pub status: StructureTargetStatusDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_json: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<StructureGoalDiagnosticDto>,
}

impl StructureGoalMetadataDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.consumer_id, "consumerId")?;
        super::goal::validate_identity(&self.goal, self.profile_id.as_deref())?;
        validation::optional_json(self.error_json.as_deref(), "errorJson")?;
        if let Some(diagnostic) = &self.diagnostic {
            diagnostic.validate()?;
            if self.error_json.is_none() {
                return Err(super::StructureRunDtoError::InvalidActivityOutcome);
            }
        }
        if (self.status == StructureTargetStatusDto::Verified) != self.error_json.is_none() {
            return Err(super::StructureRunDtoError::InvalidActivityOutcome);
        }
        Ok(())
    }
}

impl From<&StructureGoalResultDto> for StructureGoalMetadataDto {
    fn from(result: &StructureGoalResultDto) -> Self {
        Self {
            consumer_id: result.consumer_id.clone(),
            goal: result.goal.clone(),
            profile_id: result.profile_id.clone(),
            status: result.status,
            error_json: result.error_json.clone(),
            diagnostic: result.diagnostic.clone(),
        }
    }
}

impl<'de> Deserialize<'de> for StructureGoalMetadataDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureGoalMetadataDto",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            consumer_id: String,
            goal: String,
            profile_id: Option<String>,
            status: StructureTargetStatusDto,
            error_json: Option<String>,
            diagnostic: Option<StructureGoalDiagnosticDto>,
        }
        let result = Record::deserialize(deserializer)?;
        result.validate().map_err(serde::de::Error::custom)?;
        Ok(result)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureGoalSupportDto {
    pub consumer_id: String,
    pub goal: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    pub work_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence_id: Option<String>,
}

impl StructureGoalSupportDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.consumer_id, "consumerId")?;
        super::goal::validate_identity(&self.goal, self.profile_id.as_deref())?;
        validation::text(&self.work_key, "workKey")?;
        if let Some(receipt) = &self.evidence_id {
            validation::text(receipt, "evidenceId")?;
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for StructureGoalSupportDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureGoalSupportDto",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            consumer_id: String,
            goal: String,
            profile_id: Option<String>,
            work_key: String,
            evidence_id: Option<String>,
        }
        let result = Record::deserialize(deserializer)?;
        result.validate().map_err(serde::de::Error::custom)?;
        Ok(result)
    }
}
