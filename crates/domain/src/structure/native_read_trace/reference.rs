use serde::{Deserialize, Serialize};

use super::{digest, text, NativeReadPlanRef, NativeReadTraceError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReadTraceRef {
    pub storage_identity_sha256: String,
    pub trace_id: String,
    pub manifest_sha256: String,
    pub manifest_bytes: u64,
    pub selected_plan: NativeReadPlanRef,
    pub event_count: u64,
    pub plan_count: u64,
    pub page_count: u64,
}

impl NativeReadTraceRef {
    pub fn validate(&self) -> Result<(), NativeReadTraceError> {
        digest(&self.storage_identity_sha256)?;
        digest(&self.manifest_sha256)?;
        text(&self.trace_id)?;
        self.selected_plan.validate()?;
        if self.trace_id.len() > 512
            || self.manifest_bytes == 0
            || self.event_count == 0
            || self.plan_count == 0
            || self.page_count == 0
            || self.page_count > self.event_count
            || self.plan_count > self.event_count
        {
            return Err(NativeReadTraceError::Invalid("trace reference"));
        }
        Ok(())
    }
}
