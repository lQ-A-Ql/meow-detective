use serde::{Deserialize, Serialize};

use crate::structure::{ByteRange, ReadOperation, ReadOperationPlan};

use super::{digest, text, NativeReadTraceError};

pub const NATIVE_READ_PAGE_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReadPlanRef {
    pub sha256: String,
    pub root_operation_id: String,
}

impl NativeReadPlanRef {
    pub fn from_plan(plan: &ReadOperationPlan) -> Result<Self, NativeReadTraceError> {
        plan.validate()
            .map_err(|_| NativeReadTraceError::Invalid("selected plan"))?;
        Ok(Self {
            sha256: crate::structure::canonical_identity_digest(
                "native-executed-read-plan-v1",
                plan,
            )
            .map_err(|_| NativeReadTraceError::Invalid("plan identity"))?,
            root_operation_id: plan.root_operation_id.clone(),
        })
    }

    pub fn validate(&self) -> Result<(), NativeReadTraceError> {
        digest(&self.sha256)?;
        text(&self.root_operation_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReadContinuation {
    pub selected: NativeReadPlanRef,
    pub entry_operation_id: String,
    pub next_start: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReadPlanExpansion {
    pub selected: NativeReadPlanRef,
    pub entry_operation_id: String,
    pub output_range: ByteRange,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continuation: Option<NativeReadContinuation>,
}

impl NativeReadPlanExpansion {
    pub fn validate(
        &self,
        selected: &ReadOperationPlan,
        expanded: &ReadOperationPlan,
    ) -> Result<(), NativeReadTraceError> {
        if self.selected != NativeReadPlanRef::from_plan(selected)? {
            return Err(NativeReadTraceError::Invalid("expanded plan selection"));
        }
        expanded
            .validate()
            .map_err(|_| NativeReadTraceError::Invalid("expanded plan"))?;
        let entry = selected
            .operations
            .iter()
            .find(|node| node.id == self.entry_operation_id)
            .ok_or(NativeReadTraceError::Invalid("native entry"))?;
        let ReadOperation::NativeRange {
            mapping,
            range,
            page_bytes,
            ..
        } = &entry.operation
        else {
            return Err(NativeReadTraceError::Invalid("native entry"));
        };
        let root = expanded
            .operations
            .iter()
            .find(|node| node.id == expanded.root_operation_id)
            .ok_or(NativeReadTraceError::Invalid("expanded root"))?;
        let actual = root
            .operation
            .mapping()
            .ok_or(NativeReadTraceError::Invalid("expanded mapping"))?;
        if self.output_range.start() < range.start()
            || self.output_range.end() > range.end()
            || self.output_range.length() > *page_bytes
            || root.output_range != self.output_range
            || root.view_id != entry.view_id
            || actual.view_id != mapping.view_id
            || actual.adapter_id != mapping.adapter_id
            || actual.mapping_sha256 != mapping.mapping_sha256
        {
            return Err(NativeReadTraceError::Invalid("expanded mapping"));
        }
        let expected = (self.output_range.end() < range.end()).then(|| NativeReadContinuation {
            selected: self.selected.clone(),
            entry_operation_id: self.entry_operation_id.clone(),
            next_start: self.output_range.end(),
        });
        if self.continuation != expected {
            return Err(NativeReadTraceError::Invalid("expanded continuation"));
        }
        Ok(())
    }
}
