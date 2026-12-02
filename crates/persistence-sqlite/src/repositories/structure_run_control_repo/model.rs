use std::collections::BTreeSet;

use domain::structure::{RunOwner, RunState};
use serde::{Deserialize, Serialize};

use crate::repositories::structure_run_repo::RunAttemptRecord;

use super::{RunControlError, RunControlResult};

pub const MAX_CONTROL_TARGETS: usize = 4096;
pub const MAX_CONTROL_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum RunControlScope {
    Run,
    Targets { target_ids: BTreeSet<String> },
}

impl RunControlScope {
    pub fn validate(&self) -> RunControlResult<()> {
        if let Self::Targets { target_ids } = self {
            if target_ids.is_empty() || target_ids.len() > MAX_CONTROL_TARGETS {
                return Err(RunControlError::InvalidScope);
            }
            for id in target_ids {
                label(id)?;
            }
        }
        if serde_json::to_vec(self)
            .map_err(|_| RunControlError::InvalidScope)?
            .len()
            > MAX_CONTROL_BYTES
        {
            return Err(RunControlError::Limit);
        }
        Ok(())
    }

    pub fn contains(&self, target_id: &str) -> bool {
        match self {
            Self::Run => true,
            Self::Targets { target_ids } => target_ids.contains(target_id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunControlSnapshot {
    pub selection: Option<RunControlScope>,
    pub cancellation: Option<RunControlScope>,
    pub retry_from: Option<RunOwner>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunAttemptSelection {
    pub target_ids: BTreeSet<String>,
    pub work_keys: BTreeSet<String>,
    pub input_source_ids: BTreeSet<String>,
}

impl RunAttemptSelection {
    pub fn validate(&self) -> RunControlResult<()> {
        RunControlScope::Targets {
            target_ids: self.target_ids.clone(),
        }
        .validate()?;
        if self.work_keys.len() > 4096 || self.input_source_ids.len() > 1024 {
            return Err(RunControlError::Limit);
        }
        for id in &self.work_keys {
            label(id)?;
        }
        for id in &self.input_source_ids {
            if id.trim().is_empty() || id.len() > 1024 || id.chars().any(char::is_control) {
                return Err(RunControlError::InvalidScope);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRetryIntent {
    pub previous: RunOwner,
    pub previous_state: RunState,
    pub next: RunOwner,
    pub scope: RunControlScope,
    pub client_request_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunControlRetry {
    pub created: bool,
    pub attempt: RunAttemptRecord,
}

pub(super) fn label(value: &str) -> RunControlResult<()> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(RunControlError::InvalidScope);
    }
    Ok(())
}
