use serde::{Deserialize, Serialize};

use super::StructureRunError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Queued,
    Running,
    Succeeded,
    Partial,
    Failed,
    Cancelled,
    Interrupted,
}

impl RunState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Partial | Self::Failed | Self::Cancelled
        )
    }

    pub fn allows_retry(self) -> bool {
        matches!(
            self,
            Self::Partial | Self::Failed | Self::Cancelled | Self::Interrupted
        )
    }

    /// Requeueing creates a new attempt; a finished attempt cannot become queued.
    pub fn transition(self, next: Self) -> Result<Self, StructureRunError> {
        if !matches!(
            (self, next),
            (
                Self::Queued,
                Self::Running | Self::Failed | Self::Cancelled | Self::Interrupted
            ) | (
                Self::Running,
                Self::Succeeded
                    | Self::Partial
                    | Self::Failed
                    | Self::Cancelled
                    | Self::Interrupted
            )
        ) {
            return Err(StructureRunError::InvalidTransition {
                from: self,
                to: next,
            });
        }
        Ok(next)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Partial => "partial",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }
}
