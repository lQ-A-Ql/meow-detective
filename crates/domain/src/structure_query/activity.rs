use std::collections::BTreeSet;

use crate::structure::{
    ActivityState, ActivitySubject, BootstrapActivityDefinition, CapabilityKind,
    StructureBootstrapResult, StructureStage, TargetCoverage, TargetFailure, WorkIdentity,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardActivityPlan {
    pub work: WorkIdentity,
    pub stage: StructureStage,
    pub subject: ActivitySubject,
    pub scope_id: String,
    pub required_capabilities: BTreeSet<CapabilityKind>,
    pub requested_coverage: Option<TargetCoverage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivityPlan {
    Standard(Box<StandardActivityPlan>),
    Bootstrap(Box<BootstrapActivityDefinition>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureActivity {
    pub work_key: String,
    pub attempt_id: String,
    pub target_id: String,
    pub state: ActivityState,
    pub dependencies: Vec<String>,
    pub input_capability_ids: Vec<String>,
    pub plan: ActivityPlan,
    pub output_receipt: Option<String>,
    pub result: Option<StructureBootstrapResult>,
    pub error: Option<TargetFailure>,
}
