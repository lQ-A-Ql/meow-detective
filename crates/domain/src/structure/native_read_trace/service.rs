use serde::{Deserialize, Serialize};

use crate::structure::ByteRange;

use super::{digest, text, NativeReadTraceError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeReadServiceKind {
    Loaded,
    VerifiedCache,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReadService {
    pub kind: NativeReadServiceKind,
    pub unit_key: String,
    pub unit_range: ByteRange,
    pub decoded_bytes: u64,
    pub stored_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_sha256: Option<String>,
}

impl NativeReadService {
    pub fn validate(&self, complete: bool) -> Result<(), NativeReadTraceError> {
        text(&self.unit_key)?;
        if let Some(digest_value) = &self.unit_sha256 {
            digest(digest_value)?;
        }
        if self.decoded_bytes > self.unit_range.length()
            || self.kind == NativeReadServiceKind::VerifiedCache
                && (self.decoded_bytes != 0 || self.stored_bytes != 0)
            || complete && self.unit_sha256.is_none()
        {
            return Err(NativeReadTraceError::Invalid("native read service"));
        }
        Ok(())
    }
}
