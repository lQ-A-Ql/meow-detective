use serde::{Deserialize, Serialize};

use super::{EvidenceTaskResult, TaskInputIdentity};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EvidenceTaskKind {
    CarvePng,
    CarveZip,
    Digest,
    NestedImport,
    ContentIndex,
    RegistrySearch,
}

impl EvidenceTaskKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CarvePng => "carvePng",
            Self::CarveZip => "carveZip",
            Self::Digest => "digest",
            Self::NestedImport => "nestedImport",
            Self::ContentIndex => "contentIndex",
            Self::RegistrySearch => "registrySearch",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EvidenceTaskState {
    Queued,
    Running,
    Cancelling,
    Completed,
    Failed,
    Cancelled,
}

impl EvidenceTaskState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Cancelling => "cancelling",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceTask {
    pub case_id: String,
    pub task_id: String,
    pub kind: EvidenceTaskKind,
    pub state: EvidenceTaskState,
    pub input: TaskInputIdentity,
    pub bytes_processed: u64,
    pub total_bytes: u64,
    pub result: Option<EvidenceTaskResult>,
    pub error_code: Option<String>,
}
