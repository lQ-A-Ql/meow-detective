use crate::structure::{RunReference, StructureSubmission};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPlan {
    pub request_sha256: String,
    pub submission: StructureSubmission,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSummary {
    pub reference: RunReference,
    pub attempt_number: u32,
    pub event_sequence: u64,
    pub query_version: String,
    pub target_count: u64,
    pub activity_count: u64,
    pub plan: Option<RunPlan>,
    pub recovery_failure: Option<crate::structure::RunRecoveryFailure>,
    /// Current full-Run cancellation capability; the write path revalidates it atomically.
    pub can_cancel: bool,
    pub can_regenerate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPage<T> {
    pub case_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub query_version: String,
    pub event_sequence: u64,
    pub entries: Vec<T>,
    pub next_cursor: Option<String>,
}

pub struct RunPageSizing<T> {
    pub entry_bytes: fn(&T) -> Result<usize, super::RunQueryInputError>,
    pub response_bytes: fn(&RunPage<T>, usize) -> usize,
}
