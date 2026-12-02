use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize};

use super::{
    validation::{self, DtoResult, StructureRunDtoError},
    StructureGoalDiagnosticDto, StructureTargetStatusDto,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureGoalResultDto {
    pub consumer_id: String,
    pub goal: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    pub status: StructureTargetStatusDto,
    pub work_keys: BTreeSet<String>,
    pub evidence_ids: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_json: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<StructureGoalDiagnosticDto>,
}

impl StructureGoalResultDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.consumer_id, "consumerId")?;
        validate_identity(&self.goal, self.profile_id.as_deref())?;
        for value in self
            .profile_id
            .iter()
            .chain(self.work_keys.iter())
            .chain(self.evidence_ids.iter())
        {
            validation::text(value, "goalReference")?;
        }
        validation::optional_json(self.error_json.as_deref(), "errorJson")?;
        if let Some(diagnostic) = &self.diagnostic {
            diagnostic.validate()?;
            if self.error_json.is_none() {
                return Err(StructureRunDtoError::InvalidActivityOutcome);
            }
        }
        let valid = match self.status {
            StructureTargetStatusDto::Verified => {
                self.error_json.is_none()
                    && !self.work_keys.is_empty()
                    && !self.evidence_ids.is_empty()
            }
            StructureTargetStatusDto::Partial => {
                self.error_json.is_some() && !self.evidence_ids.is_empty()
            }
            _ => self.error_json.is_some(),
        };
        if !valid || (!self.evidence_ids.is_empty() && self.work_keys.is_empty()) {
            return Err(StructureRunDtoError::InvalidActivityOutcome);
        }
        Ok(())
    }
}

pub(super) fn validate_identity(goal: &str, profile: Option<&str>) -> DtoResult {
    if !matches!(
        goal,
        "inventory"
            | "namespace_query"
            | "range_read"
            | "export"
            | "analyze"
            | "event_query"
            | "historical_query"
            | "deep_verify"
            | "runtime_inspection"
    ) || (goal == "analyze") != profile.is_some()
    {
        return Err(StructureRunDtoError::InvalidActivityOutcome);
    }
    if let Some(profile) = profile {
        validation::text(profile, "profileId")?;
    }
    Ok(())
}

impl<'de> Deserialize<'de> for StructureGoalResultDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureGoalResultDto",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            consumer_id: String,
            goal: String,
            profile_id: Option<String>,
            status: StructureTargetStatusDto,
            work_keys: BTreeSet<String>,
            evidence_ids: BTreeSet<String>,
            error_json: Option<String>,
            diagnostic: Option<StructureGoalDiagnosticDto>,
        }
        let result = Record::deserialize(deserializer)?;
        result.validate().map_err(serde::de::Error::custom)?;
        Ok(result)
    }
}
