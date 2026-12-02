use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize};

use super::{StructureGoal, TargetFailure, TargetStatus};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureGoalFailure {
    MissingProducer { producer_id: String },
    UnsupportedPlatform { platform: String },
    UnsupportedScope,
    UnsupportedGoal,
    IncompleteOutput,
    Target { failure: TargetFailure },
}

/// Completion metadata for an existing consumer; this never creates an execution identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureGoalResult {
    pub consumer_id: String,
    pub goal: StructureGoal,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    pub status: TargetStatus,
    pub work_keys: BTreeSet<String>,
    pub evidence_ids: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<StructureGoalFailure>,
}

impl StructureGoalResult {
    pub fn validate(&self) -> Result<(), StructureGoalResultError> {
        text(&self.consumer_id)?;
        if (self.goal == StructureGoal::Analyze) != self.profile_id.is_some() {
            return Err(StructureGoalResultError);
        }
        for value in self
            .profile_id
            .iter()
            .chain(self.work_keys.iter())
            .chain(self.evidence_ids.iter())
        {
            text(value)?;
        }
        if let Some(error) = &self.error {
            match error {
                StructureGoalFailure::MissingProducer { producer_id } => text(producer_id)?,
                StructureGoalFailure::UnsupportedPlatform { platform }
                    if !matches!(
                        platform.as_str(),
                        "windows" | "linux" | "android" | "unknown"
                    ) =>
                {
                    return Err(StructureGoalResultError);
                }
                StructureGoalFailure::Target { failure } => {
                    failure.validate().map_err(|_| StructureGoalResultError)?;
                }
                _ => {}
            }
        }
        let valid = match self.status {
            TargetStatus::Verified => {
                self.error.is_none() && !self.work_keys.is_empty() && !self.evidence_ids.is_empty()
            }
            TargetStatus::Partial => self.error.is_some() && !self.evidence_ids.is_empty(),
            _ => self.error.is_some(),
        };
        if !valid || (!self.evidence_ids.is_empty() && self.work_keys.is_empty()) {
            return Err(StructureGoalResultError);
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for StructureGoalResult {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureGoalResult",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            consumer_id: String,
            goal: StructureGoal,
            profile_id: Option<String>,
            status: TargetStatus,
            work_keys: BTreeSet<String>,
            evidence_ids: BTreeSet<String>,
            error: Option<StructureGoalFailure>,
        }
        let result = Record::deserialize(deserializer)?;
        result.validate().map_err(serde::de::Error::custom)?;
        Ok(result)
    }
}

fn text(value: &str) -> Result<(), StructureGoalResultError> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(StructureGoalResultError);
    }
    Ok(())
}

#[derive(Debug, thiserror::Error)]
#[error("structure goal completion metadata is invalid")]
pub struct StructureGoalResultError;

pub const STRUCTURE_GOAL_REPORT_SCHEMA: &str = "structure-goal-results-v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureGoalReport {
    pub schema: String,
    pub results: Vec<StructureGoalResult>,
}

impl StructureGoalReport {
    pub fn new(results: Vec<StructureGoalResult>) -> Result<Self, StructureGoalResultError> {
        let report = Self {
            schema: STRUCTURE_GOAL_REPORT_SCHEMA.into(),
            results,
        };
        report.validate()?;
        Ok(report)
    }

    pub fn validate(&self) -> Result<(), StructureGoalResultError> {
        if self.schema != STRUCTURE_GOAL_REPORT_SCHEMA {
            return Err(StructureGoalResultError);
        }
        let mut identities = BTreeSet::new();
        for result in &self.results {
            result.validate()?;
            if !identities.insert((&result.consumer_id, result.goal, &result.profile_id)) {
                return Err(StructureGoalResultError);
            }
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for StructureGoalReport {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureGoalReport",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            schema: String,
            results: Vec<StructureGoalResult>,
        }
        let report = Record::deserialize(deserializer)?;
        report.validate().map_err(serde::de::Error::custom)?;
        Ok(report)
    }
}
