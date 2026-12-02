use domain::structure::{
    NativeReadPlanExpansion, NativeReadService, NativeReadTraceAttempt, NativeReadTraceBinding,
    NativeReadTraceRef, NativeReadTraceSuccess, ReadOperationPlan,
};
use serde::{Deserialize, Serialize};

use super::{NativeTraceError, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeTraceCursor {
    pub index: u64,
    pub page_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum NativeTraceOutcome {
    Succeeded {
        result: NativeReadTraceSuccess,
    },
    Failed {
        bytes_read: u64,
        error_kind: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        os_code: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        service: Option<NativeReadService>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeTraceRecord {
    pub attempt: NativeReadTraceAttempt,
    pub outcome: NativeTraceOutcome,
    pub plan_record_sha256: String,
}

impl NativeTraceRecord {
    pub fn validate(&self) -> Result<()> {
        self.attempt.validate()?;
        if self.plan_record_sha256.len() != 64
            || !self
                .plan_record_sha256
                .bytes()
                .all(|value| value.is_ascii_digit() || (b'a'..=b'f').contains(&value))
        {
            return Err(NativeTraceError::Binding);
        }
        match &self.outcome {
            NativeTraceOutcome::Succeeded { result } => result.validate(&self.attempt)?,
            NativeTraceOutcome::Failed {
                bytes_read,
                error_kind,
                service,
                ..
            } => {
                if *bytes_read > self.attempt.range.length()
                    || error_kind.is_empty()
                    || !error_kind
                        .bytes()
                        .all(|value| value.is_ascii_alphanumeric())
                {
                    return Err(NativeTraceError::Binding);
                }
                if let Some(service) = service {
                    service.validate(false)?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct StoredPlan {
    pub plan: ReadOperationPlan,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expansion: Option<NativeReadPlanExpansion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeTracePage {
    pub binding_sha256: String,
    pub trace_id: String,
    pub index: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<NativeTraceCursor>,
    pub records: Vec<NativeTraceRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeTraceManifest {
    pub binding: NativeReadTraceBinding,
    pub storage_identity_sha256: String,
    pub trace_id: String,
    pub event_count: u64,
    pub plan_count: u64,
    pub page_count: u64,
    pub page_rows: u32,
    pub page_bytes: u64,
    pub last_page: NativeTraceCursor,
    pub output_sha256: String,
}

impl NativeTraceManifest {
    pub(super) fn reference(&self, manifest_sha256: String) -> Result<NativeReadTraceRef> {
        self.binding.validate()?;
        let reference = NativeReadTraceRef {
            storage_identity_sha256: self.storage_identity_sha256.clone(),
            trace_id: self.trace_id.clone(),
            manifest_sha256,
            manifest_bytes: serde_json::to_vec(self)?.len() as u64,
            selected_plan: self.binding.selected_plan.clone(),
            event_count: self.event_count,
            plan_count: self.plan_count,
            page_count: self.page_count,
        };
        reference.validate()?;
        if self.page_rows == 0
            || self.page_rows > 512
            || self.page_bytes == 0
            || self.last_page.index.checked_add(1) != Some(self.page_count)
        {
            return Err(NativeTraceError::Binding);
        }
        Ok(reference)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct EventIndex {
    pub page: NativeTraceCursor,
    pub offset: u32,
}
