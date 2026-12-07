use crate::structure::{
    ActivityState, RunState, StructureGoal, StructureGoalFailure, TargetStatus,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalMetadata {
    pub consumer_id: String,
    pub goal: StructureGoal,
    pub profile_id: Option<String>,
    pub status: TargetStatus,
    pub error: Option<StructureGoalFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalSupport {
    pub consumer_id: String,
    pub goal: StructureGoal,
    pub profile_id: Option<String>,
    pub work_key: String,
    pub evidence_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunEventPayload {
    StateChanged {
        state: RunState,
    },
    ActivityRegistered {
        work_key: String,
    },
    ActivityStateChanged {
        work_key: String,
        state: ActivityState,
    },
    TargetRecorded {
        target_id: String,
    },
    GoalResultRecorded {
        result: GoalMetadata,
    },
    GoalSupportRecorded {
        support: GoalSupport,
    },
    CheckpointSaved {
        work_key: String,
        checkpoint_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunEvent {
    pub run_id: String,
    pub attempt_id: String,
    pub sequence: u64,
    pub event: RunEventPayload,
}
