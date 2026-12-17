use std::collections::BTreeSet;

use crate::structure::StructureSubmission;

pub const MAX_RUN_PAGE_BYTES: u32 = 4 * 1024 * 1024;
pub const MAX_RUN_PAGE_LIMIT: u16 = 512;
pub const MAX_RUN_CURSOR_BYTES: usize = 16 * 1024;
pub const MAX_RUN_SCOPE_TARGETS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunQueryInputError {
    #[error("structure run field is invalid: {0}")]
    Field(&'static str),
    #[error("structure run page budget is invalid")]
    PageBudget,
    #[error("structure run target scope is invalid")]
    TargetScope,
    #[error("structure run submission is invalid")]
    Submission,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRequest {
    pub case_id: String,
    pub run_id: String,
}

impl RunRequest {
    pub fn validate(&self) -> Result<(), RunQueryInputError> {
        text(&self.case_id, "case_id")?;
        text(&self.run_id, "run_id")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRunRequest {
    pub submission: StructureSubmission,
    pub client_request_key: String,
}

impl PlanRunRequest {
    pub fn validate(&self) -> Result<(), RunQueryInputError> {
        text(&self.client_request_key, "client_request_key")?;
        self.submission
            .validate()
            .map_err(|_| RunQueryInputError::Submission)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPageRequest {
    pub case_id: String,
    pub run_id: String,
    pub cursor: Option<String>,
    pub limit: u16,
    pub page_bytes: u32,
}

impl RunPageRequest {
    pub fn validate(&self) -> Result<(), RunQueryInputError> {
        text(&self.case_id, "case_id")?;
        text(&self.run_id, "run_id")?;
        if self.limit == 0
            || self.limit > MAX_RUN_PAGE_LIMIT
            || self.page_bytes == 0
            || self.page_bytes > MAX_RUN_PAGE_BYTES
        {
            return Err(RunQueryInputError::PageBudget);
        }
        if self.cursor.as_ref().is_some_and(|cursor| {
            cursor.is_empty()
                || cursor.len() > MAX_RUN_CURSOR_BYTES
                || !cursor.bytes().all(|byte| byte.is_ascii_graphic())
        }) {
            return Err(RunQueryInputError::Field("cursor"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunScope {
    Run,
    Targets { target_ids: Vec<String> },
}

impl RunScope {
    pub fn validate(&self) -> Result<(), RunQueryInputError> {
        let Self::Targets { target_ids } = self else {
            return Ok(());
        };
        if target_ids.is_empty() || target_ids.len() > MAX_RUN_SCOPE_TARGETS {
            return Err(RunQueryInputError::TargetScope);
        }
        let mut unique = BTreeSet::new();
        for target in target_ids {
            text(target, "target_id")?;
            if !unique.insert(target) {
                return Err(RunQueryInputError::TargetScope);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelRunRequest {
    pub case_id: String,
    pub run_id: String,
    pub scope: RunScope,
}

impl CancelRunRequest {
    pub fn validate(&self) -> Result<(), RunQueryInputError> {
        text(&self.case_id, "case_id")?;
        text(&self.run_id, "run_id")?;
        self.scope.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryRunRequest {
    pub case_id: String,
    pub run_id: String,
    pub scope: RunScope,
    pub client_request_key: String,
    pub regenerate_attempt_id: Option<String>,
}

impl RetryRunRequest {
    pub fn validate(&self) -> Result<(), RunQueryInputError> {
        text(&self.case_id, "case_id")?;
        text(&self.run_id, "run_id")?;
        text(&self.client_request_key, "client_request_key")?;
        if let Some(attempt) = &self.regenerate_attempt_id {
            text(attempt, "regenerate_attempt_id")?;
            if self.scope != RunScope::Run {
                return Err(RunQueryInputError::TargetScope);
            }
        }
        self.scope.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptRequest {
    pub case_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub receipt_id: String,
}

impl ReceiptRequest {
    pub fn validate(&self) -> Result<(), RunQueryInputError> {
        text(&self.case_id, "case_id")?;
        text(&self.run_id, "run_id")?;
        text(&self.attempt_id, "attempt_id")?;
        text(&self.receipt_id, "receipt_id")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunInputRequest {
    pub case_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub ticket_id: String,
}

impl RunInputRequest {
    pub fn validate(&self) -> Result<(), RunQueryInputError> {
        text(&self.case_id, "case_id")?;
        text(&self.run_id, "run_id")?;
        text(&self.attempt_id, "attempt_id")?;
        text(&self.ticket_id, "ticket_id")
    }
}

pub(super) fn text(value: &str, field: &'static str) -> Result<(), RunQueryInputError> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(RunQueryInputError::Field(field));
    }
    Ok(())
}
