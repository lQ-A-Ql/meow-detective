use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{validate_digest, validate_label, StructureRunError};

pub const MAX_RUN_REQUEST_BYTES: usize = 1024 * 1024;

/// The caller validates its request schema and supplies that schema's canonical digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunRequestEnvelope {
    pub schema: String,
    pub request_sha256: String,
    pub payload: Value,
}

impl RunRequestEnvelope {
    pub fn from_json(
        schema: impl Into<String>,
        request_sha256: impl Into<String>,
        json: &str,
    ) -> Result<Self, StructureRunError> {
        if json.len() > MAX_RUN_REQUEST_BYTES {
            return Err(StructureRunError::RequestTooLarge);
        }
        let envelope = Self {
            schema: schema.into(),
            request_sha256: request_sha256.into(),
            payload: serde_json::from_str(json)?,
        };
        envelope.validate()?;
        Ok(envelope)
    }

    pub fn validate(&self) -> Result<(), StructureRunError> {
        validate_label(&self.schema, "request_schema")?;
        validate_digest(&self.request_sha256)?;
        if !self.payload.is_object() {
            return Err(StructureRunError::InvalidRequest);
        }
        if serde_json::to_vec(&self.payload)?.len() > MAX_RUN_REQUEST_BYTES {
            return Err(StructureRunError::RequestTooLarge);
        }
        Ok(())
    }

    pub fn require_case(&self, case_id: &str) -> Result<(), StructureRunError> {
        self.validate()?;
        validate_label(case_id, "case_id")?;
        if self.payload.get("caseId").and_then(Value::as_str) != Some(case_id) {
            return Err(StructureRunError::InvalidRequest);
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for RunRequestEnvelope {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "RunRequestEnvelope",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            schema: String,
            request_sha256: String,
            payload: Value,
        }
        let envelope = Record::deserialize(deserializer)?;
        envelope.validate().map_err(serde::de::Error::custom)?;
        Ok(envelope)
    }
}
