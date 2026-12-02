use serde::{Deserialize, Serialize};

use super::{validation, EvidenceLineageError};

pub(super) const ASSERTION_DOMAIN: &str = "evidence-assertion-version-v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "IdentityRecord")]
pub struct AssertionIdentity {
    case_id: String,
    logical_key: String,
    version_id: String,
}

impl AssertionIdentity {
    pub fn new(
        case_id: impl Into<String>,
        logical_key: impl Into<String>,
        version_id: impl Into<String>,
    ) -> Result<Self, EvidenceLineageError> {
        let value = Self {
            case_id: case_id.into(),
            logical_key: logical_key.into(),
            version_id: version_id.into(),
        };
        value.validate()?;
        Ok(value)
    }

    pub fn case_id(&self) -> &str {
        &self.case_id
    }

    pub fn logical_key(&self) -> &str {
        &self.logical_key
    }

    pub fn version_id(&self) -> &str {
        &self.version_id
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        validation::text(&self.case_id, "case_id")?;
        validation::text(&self.logical_key, "logical_key")?;
        let suffix = self
            .version_id
            .strip_prefix(ASSERTION_DOMAIN)
            .and_then(|suffix| suffix.strip_prefix('-'))
            .ok_or(EvidenceLineageError::IdentityMismatch)?;
        validation::digest(suffix, "assertion_version_id")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IdentityRecord {
    case_id: String,
    logical_key: String,
    version_id: String,
}

impl TryFrom<IdentityRecord> for AssertionIdentity {
    type Error = EvidenceLineageError;

    fn try_from(value: IdentityRecord) -> Result<Self, Self::Error> {
        Self::new(value.case_id, value.logical_key, value.version_id)
    }
}
