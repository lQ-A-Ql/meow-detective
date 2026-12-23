use std::collections::BTreeSet;

use domain::structure::{SourceRevisionRef, StructureAttemptRef};
use persistence_source::analysis_results::{write_analysis_result, AnalysisResultRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use source_kernel::resources::current_pool;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;
use source_kernel::source_runtime::SnapshotAnalysisSession;

use super::{ExecutionContext, RuntimeError};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnalysisPageManifest {
    pub page_count: u64,
    pub record_count: u64,
    pub last_page: Option<AnalysisResultRef>,
    pub page_rows: u32,
    pub page_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CandidatePage {
    pub entries: Vec<CandidateInput>,
    pub next_cursor: Option<Vec<u8>>,
    pub record_count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CandidateInput {
    pub entry: super::frontier::CapabilityEntry,
    pub selector: domain::structure::TargetSelector,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GuestInputPage {
    pub ordinal: u32,
    pub input_cursor: Option<Vec<u8>>,
    pub previous_candidates: u64,
    pub candidates: CandidatePage,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Page {
    index: u64,
    previous: Option<AnalysisResultRef>,
    records: Vec<Value>,
}

pub(super) struct PageWriter<'a, 'context> {
    context: &'a ExecutionContext<'context>,
    source: SourceRevisionRef,
    label: &'static str,
    inputs: BTreeSet<String>,
    manifest: AnalysisPageManifest,
    records: Vec<Value>,
    bytes: u64,
    _permit: ResourcePermit,
}

impl<'a, 'context> PageWriter<'a, 'context> {
    pub(super) fn new(
        context: &'a ExecutionContext<'context>,
        source: &SourceRevisionRef,
        label: &'static str,
    ) -> Result<Self, RuntimeError> {
        let inputs = context.input_proofs.keys().cloned().collect();
        Self::with_inputs(context, source, label, inputs)
    }

    pub(super) fn with_inputs(
        context: &'a ExecutionContext<'context>,
        source: &SourceRevisionRef,
        label: &'static str,
        inputs: BTreeSet<String>,
    ) -> Result<Self, RuntimeError> {
        let permit = current_pool()
            .try_acquire(
                Resources {
                    bytes: context.request.resource_policy.page_bytes * 2,
                    ..Default::default()
                },
                Some(context.cancel),
            )
            .map_err(|error| super::proof_state::classify(error.into_io()))?;
        Ok(Self {
            context,
            source: source.clone(),
            label,
            inputs,
            manifest: AnalysisPageManifest {
                page_rows: context.request.resource_policy.page_rows,
                page_bytes: context.request.resource_policy.page_bytes,
                ..Default::default()
            },
            records: vec![],
            bytes: 0,
            _permit: permit,
        })
    }

    pub(super) fn max_record_bytes(&self) -> Result<u64, RuntimeError> {
        let header = serde_json::to_vec(&Page {
            index: self.manifest.page_count,
            previous: self.manifest.last_page.clone(),
            records: vec![],
        })?
        .len() as u64;
        // Leave headroom for a subsequent page's `previous` AnalysisResultRef.
        let headroom = if self.manifest.last_page.is_none() {
            768
        } else {
            32
        };
        Ok(self
            .manifest
            .page_bytes
            .saturating_sub(header.saturating_add(headroom)))
    }

    pub(super) fn fits_single_record(&self, value: &Value) -> Result<bool, RuntimeError> {
        let bytes = serde_json::to_vec(value)?.len() as u64;
        Ok(bytes <= self.max_record_bytes()?)
    }

    pub(super) fn push(&mut self, value: Value) -> Result<(), RuntimeError> {
        let bytes = serde_json::to_vec(&value)?.len() as u64;
        let policy = &self.context.request.resource_policy;
        let header = serde_json::to_vec(&Page {
            index: self.manifest.page_count,
            previous: self.manifest.last_page.clone(),
            records: vec![],
        })?
        .len() as u64;
        if !self.records.is_empty()
            && (self.records.len() >= policy.page_rows as usize
                || header + self.bytes + bytes + self.records.len() as u64 > policy.page_bytes)
        {
            self.flush()?;
        }
        self.bytes += bytes;
        self.records.push(value);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), RuntimeError> {
        if self.records.is_empty() {
            return Ok(());
        }
        let count = self.records.len() as u64;
        let page = Page {
            index: self.manifest.page_count,
            previous: self.manifest.last_page.clone(),
            records: std::mem::take(&mut self.records),
        };
        let payload = serde_json::to_value(&page)?;
        super::analysis::validate_output_budget(
            &payload,
            self.context.request.resource_policy.page_bytes,
        )?;
        let inputs = self.inputs.clone();
        let attempt = StructureAttemptRef {
            attempt_id: self.context.owner.attempt_id.clone(),
            owner: self.context.owner.owner_id.clone(),
        };
        let target = domain::structure::canonical_identity(
            "analysis-page-target-v1",
            &(&self.source, self.label, &inputs, &attempt, page.index),
        )?;
        let proof = SnapshotAnalysisSession::acquire_for_scope(
            self.context
                .resources
                .analysis_scope(self.context.case_root, &self.source)
                .map_err(super::proof_state::classify)?,
            target,
            inputs,
            attempt,
            self.label.into(),
            "analysis-pages/1".into(),
        )
        .map_err(super::proof_state::classify)?
        .seal(&payload)
        .map_err(super::proof_state::classify)?;
        self.manifest.last_page = Some(write_analysis_result(
            self.context.case_root,
            proof.receipt(),
            &payload,
        )?);
        self.manifest.page_count += 1;
        self.manifest.record_count += count;
        self.bytes = 0;
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<AnalysisPageManifest, RuntimeError> {
        self.flush()?;
        Ok(self.manifest)
    }
}
