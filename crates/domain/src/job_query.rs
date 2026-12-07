use crate::structure::RunReference;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Warning,
    Cancelling,
    Cancelled,
}

impl JobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Warning => "warning",
            Self::Cancelling => "cancelling",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_name(value: &str) -> Option<Self> {
        Some(match value {
            "pending" => Self::Pending,
            "running" => Self::Running,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "warning" => Self::Warning,
            "cancelling" => Self::Cancelling,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct JobSnapshot {
    pub id: String,
    pub name: String,
    pub scope: String,
    pub progress: u32,
    pub status: JobStatus,
    pub detail: String,
    pub warning_count: u32,
    pub skipped_count: u32,
    pub failed_count: u32,
    pub partial: bool,
    pub current_partition: Option<String>,
    pub completed_partitions: Option<u32>,
    pub total_partitions: Option<u32>,
    pub partition_progress: Option<u32>,
    pub structure_run: Option<RunReference>,
}

#[derive(Debug, Clone)]
pub struct WarningItem {
    pub id: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct TraceItem {
    pub id: String,
    pub ts: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct JobActivity {
    pub job: JobSnapshot,
    pub warning: Option<WarningItem>,
    pub trace: TraceItem,
}
