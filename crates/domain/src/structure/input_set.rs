use serde::{Deserialize, Serialize};

use super::{ActivitySubjectError, SourceCaptureRef};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputSetMember {
    pub capture: SourceCaptureRef,
    pub capability_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputSetRevision {
    pub purpose: String,
    pub policy_version: String,
    members: Vec<InputSetMember>,
}

impl InputSetRevision {
    pub fn new(
        purpose: &str,
        policy_version: &str,
        mut members: Vec<InputSetMember>,
    ) -> Result<Self, ActivitySubjectError> {
        members.sort_by(|a, b| a.capture.source.source_id.cmp(&b.capture.source.source_id));
        let revision = Self {
            purpose: purpose.into(),
            policy_version: policy_version.into(),
            members,
        };
        revision.validate()?;
        Ok(revision)
    }

    pub fn members(&self) -> &[InputSetMember] {
        &self.members
    }

    pub fn validate(&self) -> Result<(), ActivitySubjectError> {
        let first = self.members.first().ok_or(ActivitySubjectError::InputSet)?;
        if self.purpose.trim().is_empty() || self.policy_version.trim().is_empty() {
            return Err(ActivitySubjectError::InputSet);
        }
        let mut previous = None;
        let mut capabilities = std::collections::BTreeSet::new();
        for member in &self.members {
            member.capture.validate()?;
            let source = &member.capture.source;
            if source.case_id != first.capture.source.case_id
                || previous.is_some_and(|id| id >= source.source_id.as_str())
                || member.capability_id.trim().is_empty()
                || !capabilities.insert(&member.capability_id)
            {
                return Err(ActivitySubjectError::InputSet);
            }
            previous = Some(source.source_id.as_str());
        }
        Ok(())
    }
}
