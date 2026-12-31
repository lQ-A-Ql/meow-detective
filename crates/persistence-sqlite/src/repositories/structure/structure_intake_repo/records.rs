use domain::structure::{SourceCaptureRef, StructureIntakeRef, TargetFailure};

use super::StructureIntakeError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureIntakeState {
    Pending,
    Frozen,
    Observed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureIntakeRecord {
    pub input: StructureIntakeRef,
    pub request_sha256: String,
    pub locator_json: String,
    pub state: StructureIntakeState,
    pub owner_id: Option<String>,
    pub capture: Option<SourceCaptureRef>,
    pub failure: Option<TargetFailure>,
}

impl StructureIntakeRecord {
    pub fn pending(
        input: StructureIntakeRef,
        request_sha256: String,
        locator_json: String,
    ) -> Result<Self, StructureIntakeError> {
        let locator: serde_json::Value = serde_json::from_str(&locator_json)?;
        if !locator.is_object() || locator.as_object().is_none_or(|value| value.is_empty()) {
            return Err(StructureIntakeError::InvalidLocator);
        }
        let record = Self {
            input,
            request_sha256,
            locator_json: serde_json::to_string(&locator)?,
            state: StructureIntakeState::Pending,
            owner_id: None,
            capture: None,
            failure: None,
        };
        record.validate()?;
        Ok(record)
    }

    pub fn validate(&self) -> Result<(), StructureIntakeError> {
        self.input
            .validate()
            .map_err(|_| StructureIntakeError::InvalidAuthorization)?;
        if self.request_sha256.len() != 64
            || !self
                .request_sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(StructureIntakeError::InvalidAuthorization);
        }
        if self.locator_json.len() > 65536 {
            return Err(StructureIntakeError::InvalidLocator);
        }
        let locator: serde_json::Value = serde_json::from_str(&self.locator_json)?;
        if locator.as_object().is_none_or(|value| value.is_empty()) {
            return Err(StructureIntakeError::InvalidLocator);
        }
        if let Some(owner) = &self.owner_id {
            super::validate_owner(owner)?;
        }
        if let Some(capture) = &self.capture {
            capture
                .validate()
                .map_err(|_| StructureIntakeError::SourceMismatch)?;
            if capture.source.case_id != self.input.case_id
                || capture.source.source_id != self.input.source_id
                || capture.acquisition_id != self.input.acquisition_id
            {
                return Err(StructureIntakeError::SourceMismatch);
            }
        }
        if let Some(failure) = &self.failure {
            failure
                .validate()
                .map_err(|_| StructureIntakeError::InvalidAuthorization)?;
        }
        let valid = match self.state {
            StructureIntakeState::Pending => self.capture.is_none() && self.failure.is_none(),
            StructureIntakeState::Frozen | StructureIntakeState::Observed => {
                self.owner_id.is_some() && self.capture.is_some() && self.failure.is_none()
            }
            StructureIntakeState::Failed => {
                self.owner_id.is_some() && self.capture.is_none() && self.failure.is_some()
            }
        };
        if !valid {
            return Err(StructureIntakeError::InvalidAuthorization);
        }
        Ok(())
    }
}
