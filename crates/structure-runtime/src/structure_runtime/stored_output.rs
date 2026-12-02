use std::sync::Arc;

use domain::structure::{
    ActivityState, ReadOperationPlan, SnapshotAnalysisReceipt, StructureAttemptRef, TargetResult,
};
use persistence_source::analysis_results::{
    read_analysis_result_with_scope, write_analysis_result_with_scope, AnalysisResultRef,
    AnalysisResultScope,
};
use persistence_sqlite::repositories::{
    structure_activity_repo::StructureActivityRepo,
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_repo::{RunCheckpoint, StructureRunRepo},
};
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::snapshot_analysis::{
    SnapshotAnalysisProof, SnapshotAnalysisSession,
};

use super::{
    coordinator::Coordinator, frontier::CapabilityEntry, ActivityDefinition, ActivityOutput,
    ActivityProof, NativeActivityResult, RuntimeError,
};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct StoredOutput {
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
) -> Result<Option<RunCheckpoint>, RuntimeError> {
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
        (None, None) => return Ok(None),
        _ => return Err(RuntimeError::InvalidOutput),
    };
    let stored = StoredOutput {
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
    };
    Ok(Some(RunCheckpoint {
        checkpoint_id: output.proof.id().into(),
        payload: serde_json::to_value(stored).map_err(|_| RuntimeError::InvalidOutput)?,
    }))
}

/// Adjusts only reference metadata after the native body has already been sealed.
pub(in crate::structure_runtime) fn with_target_results(
    checkpoint: &RunCheckpoint,
    results: &[TargetResult],
) -> Result<RunCheckpoint, RuntimeError> {
    let mut stored: StoredOutput = serde_json::from_value(checkpoint.payload.clone())
        .map_err(|_| RuntimeError::InvalidOutput)?;
    if results
        .iter()
        .any(|result| !stored.target_results.contains(result))
    {
        return Err(RuntimeError::InvalidOutput);
    }
    stored.suppressed_target_results.extend(
        stored
            .target_results
            .iter()
            .filter(|result| !results.contains(result))
            .cloned(),
    );
    stored.target_results = results.to_vec();
    Ok(RunCheckpoint {
        checkpoint_id: checkpoint.checkpoint_id.clone(),
        payload: serde_json::to_value(stored).map_err(|_| RuntimeError::InvalidOutput)?,
    })
}

impl Coordinator<'_> {
    pub(super) fn restore_outputs(
        &mut self,
        keys: &std::collections::BTreeSet<String>,
    ) -> Result<(), RuntimeError> {
        let owner = self.start.owner;
        for key in super::persistence::registration_order(&self.dag, keys)? {
            if self.states[&key] != ActivityState::Succeeded {
                continue;
            }
            let repository = StructureRunRepo::new(self.start.connection);
            let activity = StructureActivityRepo::new(self.start.connection)
                .get(&owner.key.case_id, &self.activity_run_id, &key)?
                .ok_or(RuntimeError::LostOwner)?;
            let receipt_id = activity
                .output_receipt
                .as_deref()
                .ok_or(RuntimeError::InvalidOutput)?;
            let checkpoint =
                repository.get_checkpoint(&owner.key, &owner.attempt_id, &key, receipt_id)?;
            if let Some(failure) =
                repository.activity_unavailability(&owner.key, &owner.attempt_id, &key)?
            {
                self.target_control.record_unavailable(&key, failure);
                if let Some(checkpoint) = checkpoint {
                    let stored: StoredOutput = serde_json::from_value(checkpoint.payload)
                        .map_err(|_| RuntimeError::InvalidOutput)?;
                    self.record_control_capabilities(&key, &stored.capabilities)?;
                }
                continue;
            }
            let Some(checkpoint) = checkpoint else {
                continue;
            };
            let stored: StoredOutput = serde_json::from_value(checkpoint.payload)
                .map_err(|_| RuntimeError::InvalidOutput)?;
            let definition = self
                .dag
                .get(&key)
                .ok_or(RuntimeError::InvalidDefinition)?
                .clone();
            if let Some(failure) = self
                .target_control
                .unavailable_dependency(&self.dag, &key)?
            {
                self.record_control_capabilities(&key, &stored.capabilities)?;
                self.target_control.record_unavailable(&key, failure);
                continue;
            }
            let output =
                stored.restore(&self.start, &definition, owner, &checkpoint.checkpoint_id)?;
            self.validate_inputs(&definition, &output)?;
            if let Some(native) = &output.native {
                native.validate_stored(
                    self.start.connection,
                    self.start.case_root,
                    self.start.cancel,
                )?;
            }
            let prepared = self
                .capabilities
                .prepare_batch(&output.capabilities, &mut self.frontier)
                .map_err(super::completion_fence::publication_error)?;
            let restored = self
                .start
                .registry
                .get(&definition.work.adapter_id, &definition.work.operation_id)
                .ok_or(RuntimeError::MissingOperation)?
                .restore(
                    &definition,
                    &output,
                    &super::ExecutionContext {
                        connection: self.start.connection,
                        case_root: self.start.case_root,
                        request: self.start.request,
                        owner,
                        batch: &self.batch,
                        input_proofs: &self.proofs,
                        cancel: self.start.cancel,
                        resources: &self.resources,
                        consumers: &self.target_control.consumers(&key)?,
                    },
                );
            match restored {
                Ok(()) => {}
                Err(RuntimeError::Target(failure)) => {
                    drop(prepared);
                    self.record_control_capabilities(&key, &output.capabilities)?;
                    self.target_control.record_unavailable(&key, failure);
                    continue;
                }
                Err(error) => return Err(error),
            }
            let ids = prepared.publish();
            self.publish_output(&key, output, ids)?;
        }
        Ok(())
    }
}

impl StoredOutput {
    fn restore(
        self,
        start: &super::RuntimeStart<'_>,
        definition: &ActivityDefinition,
        owner: &domain::structure::RunOwner,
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
        let proof = restore_proof(start, &receipt, native.as_ref(), &stored.output)?;
        if proof.receipt() != &receipt {
            return Err(RuntimeError::InvalidOutput);
        }
        let analysis = self
            .analysis_profile
            .map(|profile_id| super::LayerAnalysisResult {
                profile_id,
                source_revision: receipt.source_revision.clone(),
                details: stored.output,
                receipt: receipt.clone(),
                storage: self.reference,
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
        let published = self.target_results;
        let mut full_results = published.clone();
        full_results.extend(self.suppressed_target_results);
        let mut output = ActivityOutput {
            proof: Arc::new(ActivityProof::Snapshot(Box::new(proof))),
            capabilities: self.capabilities,
            target_results: full_results,
            analysis,
            native,
            read_plan: self.read_plan,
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
) -> Result<SnapshotAnalysisProof, RuntimeError> {
    let scope = if native.is_some_and(NativeActivityResult::requires_registered_scope) {
        evidence_access::structure_access::acquire_registered_scope(
            start.connection,
            start.case_root,
            &receipt.source_revision,
        )
        .map_err(super::registered::target_error)?
    } else {
        source_kernel::source_runtime::read_scope::SourceReadScope::acquire(
            start.case_root,
            &receipt.source_revision,
        )?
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
