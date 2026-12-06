use serde::{Deserialize, Serialize};

mod observed;
mod reference;
mod selected;
mod selection;
mod service;
pub use observed::{NativeObjectReadState, NativeReadObservation};
pub use reference::NativeReadTraceRef;
pub use selected::{
    NativeReadContinuation, NativeReadPlanExpansion, NativeReadPlanRef, NATIVE_READ_PAGE_BYTES,
};
pub use selection::{NativeReadSelectedInput, NativeReadSelection, NativeReadSelectionBranch};
pub use service::{NativeReadService, NativeReadServiceKind};

use super::{
    BackingVersionRef, ByteRange, ByteRangeSet, NativeAlgorithmRef, SourceRevisionRef,
    StructureAttemptRef,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReadTraceBinding {
    pub source_revision: SourceRevisionRef,
    pub dependency_revisions: Vec<SourceRevisionRef>,
    pub scope_fingerprint: String,
    pub generation_identity: String,
    pub target_fingerprint: String,
    pub ranges: ByteRangeSet,
    pub attempt: StructureAttemptRef,
    pub selected_plan: NativeReadPlanRef,
}

impl NativeReadTraceBinding {
    pub fn validate(&self) -> Result<(), NativeReadTraceError> {
        revision(&self.source_revision)?;
        digest(&self.scope_fingerprint)?;
        self.selected_plan.validate()?;
        for value in [
            &self.generation_identity,
            &self.target_fingerprint,
            &self.attempt.attempt_id,
            &self.attempt.owner,
        ] {
            text(value)?;
        }
        self.ranges
            .validate()
            .map_err(|_| NativeReadTraceError::Invalid("ranges"))?;
        for dependency in &self.dependency_revisions {
            revision(dependency)?;
            if dependency.case_id != self.source_revision.case_id {
                return Err(NativeReadTraceError::Invalid("dependency case"));
            }
        }
        if !self.dependency_revisions.contains(&self.source_revision)
            || self
                .dependency_revisions
                .windows(2)
                .any(|pair| pair[0].source_id >= pair[1].source_id)
        {
            return Err(NativeReadTraceError::Invalid("dependency order"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeReadTraceKind {
    Operation,
    Leaf,
    CacheReuse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReadTraceAttempt {
    pub plan_sha256: String,
    pub sequence: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_sequence: Option<u64>,
    pub operation_id: String,
    pub range: ByteRange,
    pub role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub algorithm: Option<NativeAlgorithmRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backing: Option<BackingVersionRef>,
    pub kind: NativeReadTraceKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_reads: Option<Vec<NativeReadObservation>>,
}

impl NativeReadTraceAttempt {
    pub fn validate_native_inputs(
        &self,
        operation: &super::ReadOperation,
        dependencies: &[SourceRevisionRef],
    ) -> Result<(), NativeReadTraceError> {
        let Some(reads) = &self.native_reads else {
            return Ok(());
        };
        if self.kind != NativeReadTraceKind::Operation
            || !matches!(operation, super::ReadOperation::NativeRange { mapping, .. }
                if matches!(mapping.adapter_id.as_str(), "fs-btrfs" | "ceph-rbd"))
            || reads
                .iter()
                .flat_map(|read| read.sources())
                .any(|source| !dependencies.contains(source))
        {
            return Err(NativeReadTraceError::Invalid("native observation inputs"));
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), NativeReadTraceError> {
        digest(&self.plan_sha256)?;
        if let Some(reads) = &self.native_reads {
            for read in reads {
                read.validate()?;
            }
        }
        text(&self.operation_id)?;
        text(&self.role)?;
        if self
            .parent_sequence
            .is_some_and(|parent| parent >= self.sequence)
            || (self.kind == NativeReadTraceKind::Leaf) != self.backing.is_some()
        {
            return Err(NativeReadTraceError::Invalid("operation identity"));
        }
        if let Some(backing) = &self.backing {
            backing
                .validate()
                .map_err(|_| NativeReadTraceError::Invalid("backing identity"))?;
        }
        if let Some(algorithm) = &self.algorithm {
            text(&algorithm.id)?;
            text(&algorithm.version)?;
            digest(&algorithm.parameters_sha256)?;
            digest(&algorithm.version_witness_sha256)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeReadTraceSuccess {
    pub bytes_read: u64,
    pub output_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_from: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<NativeReadService>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<NativeReadSelection>,
}

impl NativeReadTraceSuccess {
    pub fn validate(&self, attempt: &NativeReadTraceAttempt) -> Result<(), NativeReadTraceError> {
        attempt.validate()?;
        digest(&self.output_sha256)?;
        if let Some(service) = &self.service {
            service.validate(true)?;
        }
        if let Some(selection) = &self.selection {
            selection.validate(attempt)?;
        }
        if self.bytes_read > attempt.range.length()
            || self
                .cached_from
                .is_some_and(|previous| previous >= attempt.sequence)
            || (attempt.kind == NativeReadTraceKind::CacheReuse) != self.cached_from.is_some()
            || self.cached_from.is_some() && self.bytes_read != 0
        {
            return Err(NativeReadTraceError::Invalid("read outcome"));
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NativeReadTraceError {
    #[error("native read trace {0} is invalid")]
    Invalid(&'static str),
}

fn text(value: &str) -> Result<(), NativeReadTraceError> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(NativeReadTraceError::Invalid("text"));
    }
    Ok(())
}

fn digest(value: &str) -> Result<(), NativeReadTraceError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(NativeReadTraceError::Invalid("digest"));
    }
    Ok(())
}

fn revision(value: &SourceRevisionRef) -> Result<(), NativeReadTraceError> {
    text(&value.case_id)?;
    text(&value.source_id)?;
    if value.revision == 0 {
        return Err(NativeReadTraceError::Invalid("source revision"));
    }
    Ok(())
}
