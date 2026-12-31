use super::{storage, LineageRepoError, LineageRepoResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionRequest {
    pub projection: String,
}

impl ProjectionRequest {
    pub fn validate(&self) -> LineageRepoResult<()> {
        storage::text(&self.projection)?;
        if self.projection.len() > 512 {
            return Err(LineageRepoError::Limit("projection name"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionState {
    Pending,
    Running,
    Failed,
    Completed,
}

impl ProjectionState {
    pub(super) fn parse(value: &str) -> LineageRepoResult<Self> {
        match value {
            "pending" => Ok(Self::Pending),
            "running" => Ok(Self::Running),
            "failed" => Ok(Self::Failed),
            "completed" => Ok(Self::Completed),
            _ => Err(LineageRepoError::Invalid("projection state")),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectionProgress {
    pub completed_items: u64,
    pub cursor: Option<String>,
}

impl ProjectionProgress {
    pub fn validate(&self) -> LineageRepoResult<()> {
        storage::number(self.completed_items)?;
        if self
            .cursor
            .as_ref()
            .is_some_and(|cursor| cursor.is_empty() || cursor.len() > 16384)
        {
            return Err(LineageRepoError::Limit("projection cursor bytes"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionClaim {
    pub case_id: String,
    pub intent_id: String,
    pub owner_id: String,
    pub attempt_number: u32,
}

impl ProjectionClaim {
    pub fn validate(&self) -> LineageRepoResult<()> {
        storage::text(&self.case_id)?;
        storage::text(&self.intent_id)?;
        storage::text(&self.owner_id)?;
        if self.owner_id.len() > 512
            || self.attempt_number == 0
            || self.attempt_number > i32::MAX as u32
        {
            return Err(LineageRepoError::Invalid("projection claim"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionIntent {
    pub case_id: String,
    pub intent_id: String,
    pub assertion_version_id: String,
    pub projection: String,
    pub manifest_sha256: String,
    pub ledger_sequence: u64,
    pub state: ProjectionState,
    pub claim: Option<ProjectionClaim>,
    pub lease_until_ms: Option<u64>,
    pub progress: ProjectionProgress,
    pub failure_code: Option<String>,
}
