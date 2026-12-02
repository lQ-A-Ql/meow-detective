use serde::{Deserialize, Serialize};

use super::{
    validation::{self, DtoResult},
    wire, StructureActivityStateDto, StructureRunDtoError, StructureRunStateDto,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureRunEventPayloadDto {
    StateChanged {
        state: StructureRunStateDto,
    },
    ActivityRegistered {
        #[serde(deserialize_with = "wire::text")]
        work_key: String,
    },
    ActivityStateChanged {
        #[serde(deserialize_with = "wire::text")]
        work_key: String,
        state: StructureActivityStateDto,
    },
    TargetRecorded {
        #[serde(deserialize_with = "wire::text")]
        target_id: String,
    },
    GoalResultRecorded {
        result: super::StructureGoalMetadataDto,
    },
    GoalSupportRecorded {
        support: super::StructureGoalSupportDto,
    },
    CheckpointSaved {
        #[serde(deserialize_with = "wire::text")]
        work_key: String,
        #[serde(deserialize_with = "wire::text")]
        checkpoint_id: String,
    },
}

impl StructureRunEventPayloadDto {
    pub fn validate(&self) -> DtoResult {
        match self {
            Self::StateChanged { .. } => Ok(()),
            Self::ActivityRegistered { work_key } | Self::ActivityStateChanged { work_key, .. } => {
                validation::text(work_key, "workKey")
            }
            Self::TargetRecorded { target_id } => validation::text(target_id, "targetId"),
            Self::GoalResultRecorded { result } => result.validate(),
            Self::GoalSupportRecorded { support } => support.validate(),
            Self::CheckpointSaved {
                work_key,
                checkpoint_id,
            } => {
                validation::text(work_key, "workKey")?;
                validation::text(checkpoint_id, "checkpointId")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunEventDto {
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub attempt_id: String,
    /// Monotonic within a run, including events from later attempts.
    #[serde(deserialize_with = "wire::positive_sequence")]
    pub sequence: String,
    pub event: StructureRunEventPayloadDto,
}

impl StructureRunEventDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        validation::text(&self.attempt_id, "attemptId")?;
        if validation::decimal(&self.sequence, "sequence")? == 0 {
            return Err(StructureRunDtoError::InvalidEventOrder);
        }
        self.event.validate()
    }

    pub fn validate_after(&self, previous: &Self) -> DtoResult {
        self.validate()?;
        previous.validate()?;
        if self.run_id != previous.run_id
            || validation::decimal(&self.sequence, "sequence")?
                <= validation::decimal(&previous.sequence, "sequence")?
        {
            return Err(StructureRunDtoError::InvalidEventOrder);
        }
        Ok(())
    }
}
