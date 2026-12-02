use serde::{Deserialize, Deserializer, Serialize};

use super::{validate_label, StructureRunError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunKey {
    pub case_id: String,
    pub run_id: String,
}

impl RunKey {
    pub fn validate(&self) -> Result<(), StructureRunError> {
        validate_label(&self.case_id, "case_id")?;
        validate_label(&self.run_id, "run_id")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunOwner {
    pub key: RunKey,
    pub attempt_id: String,
    pub owner_id: String,
}

impl RunOwner {
    pub fn validate(&self) -> Result<(), StructureRunError> {
        self.key.validate()?;
        validate_label(&self.attempt_id, "attempt_id")?;
        validate_label(&self.owner_id, "owner_id")
    }

    /// Each attempt uses a separate namespace in the existing activity ledger.
    pub fn activity_run_id(&self) -> Result<String, StructureRunError> {
        self.validate()?;
        Ok(super::super::canonical_identity(
            "structure-run-attempt-v1",
            &(&self.key, &self.attempt_id),
        )?)
    }
}

impl<'de> Deserialize<'de> for RunKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(remote = "RunKey", rename_all = "camelCase", deny_unknown_fields)]
        struct Record {
            case_id: String,
            run_id: String,
        }
        let key = Record::deserialize(deserializer)?;
        key.validate().map_err(serde::de::Error::custom)?;
        Ok(key)
    }
}

impl<'de> Deserialize<'de> for RunOwner {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(remote = "RunOwner", rename_all = "camelCase", deny_unknown_fields)]
        struct Record {
            key: RunKey,
            attempt_id: String,
            owner_id: String,
        }
        let owner = Record::deserialize(deserializer)?;
        owner.validate().map_err(serde::de::Error::custom)?;
        Ok(owner)
    }
}
