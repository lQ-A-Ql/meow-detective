use std::collections::BTreeSet;

use domain::structure::{
    ActivityState, RunKey, RunOwner, RunRequestEnvelope, RunState, TargetFailure,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::structure_activity_repo::ActivityRecord;
use super::{storage, RunRepoResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRegistration {
    pub owner: RunOwner,
    pub client_request_key: String,
    pub request: RunRequestEnvelope,
    pub engine_version: String,
    pub policy_version: String,
    pub job_id: Option<String>,
}

impl RunRegistration {
    pub fn validate(&self) -> RunRepoResult<()> {
        self.owner.validate()?;
        self.request.require_case(&self.owner.key.case_id)?;
        storage::label(&self.client_request_key)?;
        storage::label(&self.engine_version)?;
        storage::label(&self.policy_version)?;
        if let Some(job_id) = &self.job_id {
            storage::label(job_id)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    pub registration: RunRegistration,
    pub state: RunState,
    pub attempt_number: u32,
    pub event_sequence: u64,
}

impl RunRecord {
    pub fn key(&self) -> &RunKey {
        &self.registration.owner.key
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCreation {
    pub created: bool,
    pub run: RunRecord,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunAttemptRecord {
    pub owner: RunOwner,
    pub number: u32,
    pub state: RunState,
}

/// The existing activity record remains the only owner of activity execution state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunActivityRegistration {
    pub activity: ActivityRecord,
    pub definition: Value,
    pub dependencies: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunActivity {
    pub registration: RunActivityRegistration,
    pub checkpoint: Option<RunCheckpoint>,
}

#[derive(Debug, Clone, Copy)]
pub struct RunActivityUpdate<'a> {
    pub work_key: &'a str,
    pub expected: ActivityState,
    pub next: ActivityState,
    pub receipt: Option<&'a str>,
    pub failure: Option<&'a TargetFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCheckpoint {
    pub checkpoint_id: String,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum RunEvent {
    StateChanged {
        state: RunState,
    },
    ActivityRegistered {
        work_key: String,
    },
    ActivityStateChanged {
        work_key: String,
        state: ActivityState,
        #[serde(skip_serializing_if = "Option::is_none")]
        receipt: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        failure: Option<TargetFailure>,
    },
    TargetRecorded {
        target_id: String,
    },
    GoalResultRecorded {
        consumer_id: String,
        goal: domain::structure::StructureGoal,
        profile_id: Option<String>,
        status: domain::structure::TargetStatus,
        error: Option<domain::structure::StructureGoalFailure>,
    },
    GoalSupportRecorded {
        consumer_id: String,
        goal: domain::structure::StructureGoal,
        profile_id: Option<String>,
        work_key: String,
        evidence_id: Option<String>,
    },
    CheckpointSaved {
        work_key: String,
        checkpoint_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunEventRecord {
    pub sequence: u64,
    pub attempt_id: String,
    pub event: RunEvent,
}

impl RunEvent {
    pub(super) fn work_key(&self) -> Option<&str> {
        match self {
            Self::ActivityRegistered { work_key }
            | Self::ActivityStateChanged { work_key, .. }
            | Self::CheckpointSaved { work_key, .. }
            | Self::GoalSupportRecorded { work_key, .. } => Some(work_key),
            Self::StateChanged { .. }
            | Self::TargetRecorded { .. }
            | Self::GoalResultRecorded { .. } => None,
        }
    }
}
