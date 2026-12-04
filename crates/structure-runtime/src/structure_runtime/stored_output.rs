use std::sync::Arc;

use domain::structure::{
    ReadOperationPlan, SnapshotAnalysisReceipt, StructureAttemptRef, TargetResult,
};
use persistence_source::analysis_results::{
    read_analysis_result_with_scope, write_analysis_result_with_scope, AnalysisResultRef,
    AnalysisResultScope,
};
use persistence_sqlite::repositories::{
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_repo::RunCheckpoint,
};
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::snapshot_analysis::{
    SnapshotAnalysisProof, SnapshotAnalysisSession,
};

use super::{
    frontier::CapabilityEntry, ActivityDefinition, ActivityOutput, ActivityProof,
    NativeActivityResult, RuntimeError,
};

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum StoredOutput {
    Range(RangeOutput),
    Snapshot(SnapshotOutput),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RangeOutput {
    capabilities: Vec<CapabilityEntry>,
    target_results: Vec<TargetResult>,
    suppressed_target_results: Vec<TargetResult>,
    read_plan: Option<ReadOperationPlan>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SnapshotOutput {
    reference: AnalysisResultRef,
    native_kind: Option<String>,
    source_complete: Option<bool>,
    processing_complete: Option<bool>,
    analysis_profile: Option<String>,
    capabilities: Vec<CapabilityEntry>,
    target_results: Vec<TargetResult>,
    suppressed_target_results: Vec<TargetResult>,
    read_plan: Option<ReadOperationPlan>,
    scope: AnalysisResultScope,
}

pub(super) fn prepare(
    start: &super::RuntimeStart<'_>,
    output: &ActivityOutput,
) -> Result<RunCheckpoint, RuntimeError> {
    let stored = match output.proof.as_ref() {
        ActivityProof::Range(_) if output.native.is_none() && output.analysis.is_none() => {
            StoredOutput::Range(RangeOutput {
                capabilities: output.capabilities.clone(),
                target_results: output.target_results.clone(),
                suppressed_target_results: Vec::new(),
                read_plan: output.read_plan.clone(),
            })
        }
        ActivityProof::Snapshot(_) => StoredOutput::Snapshot(prepare_snapshot(start, output)?),
        _ => return Err(RuntimeError::InvalidOutput),
    };
    Ok(RunCheckpoint {
        checkpoint_id: output.proof.id().into(),
        payload: serde_json::to_value(stored).map_err(|_| RuntimeError::InvalidOutput)?,
    })
}

fn prepare_snapshot(
    start: &super::RuntimeStart<'_>,
    output: &ActivityOutput,
) -> Result<SnapshotOutput, RuntimeError> {
    let (reference, native_kind, analysis_profile, scope) = match (&output.native, &output.analysis)
    {
        (Some(native), None) => {
            let ActivityProof::Snapshot(proof) = output.proof.as_ref() else {
                return Err(RuntimeError::InvalidOutput);
            };
            let kind = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(
                start.connection,
            )
            .source_kind(&domain::DataSourceId(
                native.source_capture().source.source_id.clone(),
            ))?;
            let scope = if matches!(native, NativeActivityResult::Observation(_))
                && matches!(
                    kind,
                    domain::DataSourceKind::Raw | domain::DataSourceKind::E01
                ) {
                AnalysisResultScope::VerifiedPhysical
            } else {
                AnalysisResultScope::PublishedGeneration
            };
            let reference = write_analysis_result_with_scope(
                start.case_root,
                proof.receipt(),
                &native.payload()?,
                scope,
            )?;
            (reference, Some(native.kind().into()), None, scope)
        }
        (None, Some(analysis)) => (
            analysis.storage.clone(),
            None,
            Some(analysis.profile_id.clone()),
            AnalysisResultScope::PublishedGeneration,
        ),
        _ => return Err(RuntimeError::InvalidOutput),
    };
    Ok(SnapshotOutput {
        reference,
        native_kind,
        source_complete: output
            .native
            .as_ref()
            .and_then(NativeActivityResult::source_complete),
        processing_complete: output
            .analysis
            .as_ref()
            .map(super::LayerAnalysisResult::processing_complete)
            .transpose()?
            .flatten(),
        analysis_profile,
        capabilities: output.capabilities.clone(),
        target_results: output.target_results.clone(),
        suppressed_target_results: Vec::new(),
        read_plan: output.read_plan.clone(),
        scope,
    })
}

/// Adjusts only reference metadata after the native body has already been sealed.
pub(in crate::structure_runtime) fn with_target_results(
    checkpoint: &RunCheckpoint,
    results: &[TargetResult],
) -> Result<RunCheckpoint, RuntimeError> {
    let mut stored: StoredOutput = serde_json::from_value(checkpoint.payload.clone())
        .map_err(|_| RuntimeError::InvalidOutput)?;
    let (target_results, suppressed) = match &mut stored {
        StoredOutput::Range(value) => (
            &mut value.target_results,
            &mut value.suppressed_target_results,
        ),
        StoredOutput::Snapshot(value) => (
            &mut value.target_results,
            &mut value.suppressed_target_results,
        ),
    };
    if results
        .iter()
        .any(|result| !target_results.contains(result))
    {
        return Err(RuntimeError::InvalidOutput);
    }
    suppressed.extend(
        target_results
            .iter()
            .filter(|result| !results.contains(result))
            .cloned(),
    );
    *target_results = results.to_vec();
    Ok(RunCheckpoint {
        checkpoint_id: checkpoint.checkpoint_id.clone(),
        payload: serde_json::to_value(stored).map_err(|_| RuntimeError::InvalidOutput)?,
    })
}

impl StoredOutput {
    pub(super) fn capabilities(&self) -> &[CapabilityEntry] {
        match self {
            Self::Range(output) => &output.capabilities,
            Self::Snapshot(output) => &output.capabilities,
        }
    }

    pub(super) fn restore(
        &self,
        start: &super::RuntimeStart<'_>,
        definition: &ActivityDefinition,
        batch: &source_kernel::source_runtime::verification::VerificationBatch,
        resources: &super::run_resources::RunResources,
        receipt_id: &str,
    ) -> Result<ActivityOutput, RuntimeError> {
        match self {
            Self::Range(output) => output.restore(start, definition, batch, resources, receipt_id),
            Self::Snapshot(output) => {
                output.restore(start, definition, start.owner, resources, receipt_id)
            }
        }
    }
}

impl RangeOutput {
    fn restore(
        &self,
        start: &super::RuntimeStart<'_>,
        definition: &ActivityDefinition,
        batch: &source_kernel::source_runtime::verification::VerificationBatch,
        resources: &super::run_resources::RunResources,
        receipt_id: &str,
    ) -> Result<ActivityOutput, RuntimeError> {
        let receipt = StructureReceiptRepo::new(start.connection)
            .get_for_run(start.owner, receipt_id)?
            .ok_or(RuntimeError::InvalidOutput)?;
        let StoredStructureReceipt::Range(receipt) = receipt else {
            return Err(RuntimeError::InvalidOutput);
        };
        let source = receipt.source_revision.clone();
        let proof = batch
            .restore(receipt, start.cancel, || {
                resources
                    .source_scope(start.connection, start.case_root, &source)
                    .map_err(std::io::Error::other)
            })
            .map_err(super::proof_state::classify)?;
        let mut output = ActivityOutput {
            proof: Arc::new(ActivityProof::Range(proof)),
            capabilities: self.capabilities.clone(),
            target_results: self
                .target_results
                .iter()
                .chain(&self.suppressed_target_results)
                .cloned()
                .collect(),
            analysis: None,
            native: None,
            read_plan: self.read_plan.clone(),
        };
        output.validate_binding(definition)?;
        output.target_results.clone_from(&self.target_results);
        Ok(output)
    }
}

impl SnapshotOutput {
    fn restore(
        &self,
        start: &super::RuntimeStart<'_>,
        definition: &ActivityDefinition,
        owner: &domain::structure::RunOwner,
        resources: &super::run_resources::RunResources,
        receipt_id: &str,
    ) -> Result<ActivityOutput, RuntimeError> {
        let receipt = StructureReceiptRepo::new(start.connection)
            .get_for_run(owner, receipt_id)?
            .ok_or(RuntimeError::InvalidOutput)?;
        let StoredStructureReceipt::Snapshot(receipt) = receipt else {
            return Err(RuntimeError::InvalidOutput);
        };
        let stored = read_analysis_result_with_scope(
            start.case_root,
            &receipt.source_revision,
            receipt_id,
            self.scope,
        )?;
        if stored.reference != self.reference || stored.receipt != receipt {
            return Err(RuntimeError::InvalidOutput);
        }
        let native = self
            .native_kind
            .as_ref()
            .map(|kind| {
                serde_json::from_value::<NativeActivityResult>(
                    serde_json::json!({"kind":kind,"result":stored.output.clone()}),
                )
            })
            .transpose()
            .map_err(|_| RuntimeError::InvalidOutput)?;
        if self.source_complete
            != native
                .as_ref()
                .and_then(NativeActivityResult::source_complete)
        {
            return Err(RuntimeError::InvalidOutput);
        }
        let proof = restore_proof(start, &receipt, native.as_ref(), &stored.output, resources)?;
        if proof.receipt() != &receipt {
            return Err(RuntimeError::InvalidOutput);
        }
        let analysis =
            self.analysis_profile
                .as_ref()
                .map(|profile_id| super::LayerAnalysisResult {
                    profile_id: profile_id.clone(),
                    source_revision: receipt.source_revision.clone(),
                    details: stored.output,
                    receipt: receipt.clone(),
                    storage: self.reference.clone(),
                });
        if self.processing_complete
            != analysis
                .as_ref()
                .map(super::LayerAnalysisResult::processing_complete)
                .transpose()?
                .flatten()
        {
            return Err(RuntimeError::InvalidOutput);
        }
        let published = self.target_results.clone();
        let mut full_results = published.clone();
        full_results.extend(self.suppressed_target_results.clone());
        let mut output = ActivityOutput {
            proof: Arc::new(ActivityProof::Snapshot(Box::new(proof))),
            capabilities: self.capabilities.clone(),
            target_results: full_results,
            analysis,
            native,
            read_plan: self.read_plan.clone(),
        };
        output.validate_binding(definition)?;
        output.target_results = published;
        Ok(output)
    }
}

fn restore_proof(
    start: &super::RuntimeStart<'_>,
    receipt: &SnapshotAnalysisReceipt,
    native: Option<&NativeActivityResult>,
    payload: &serde_json::Value,
    resources: &super::run_resources::RunResources,
) -> Result<SnapshotAnalysisProof, RuntimeError> {
    let scope = if native.is_some_and(NativeActivityResult::requires_registered_scope) {
        resources
            .source_scope(start.connection, start.case_root, &receipt.source_revision)
            .map_err(super::registered::target_error)?
    } else {
        resources
            .analysis_scope(start.case_root, &receipt.source_revision)
            .map_err(super::proof_state::classify)?
    };
    Ok(SnapshotAnalysisSession::acquire_for_scope(
        scope,
        receipt.target_id.clone(),
        receipt.input_capability_ids.clone(),
        StructureAttemptRef {
            attempt_id: start.owner.attempt_id.clone(),
            owner: start.owner.owner_id.clone(),
        },
        receipt.verifier_id.clone(),
        receipt.policy_version.clone(),
    )?
    .seal(payload)?)
}
