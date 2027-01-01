use domain::structure::{ActivityState, ResourceKind, RunOwner, TargetStatus};
use persistence_sqlite::repositories::RunActivityUpdate;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureReceiptScope;
use persistence_sqlite::repositories::StructureRunRepo;

use source_kernel::resources::Workspace;

use super::{
    coordinator::Coordinator, frontier::FrontierError, investigation_task::PendingInvestigation,
    proof_state, ActivityDefinition, ActivityOutput, ActivityProof, RuntimeError, RuntimeStart,
};

impl<'case> Coordinator<'case> {
    pub(super) fn complete(
        &mut self,
        key: &str,
        definition: &ActivityDefinition,
        mut output: ActivityOutput,
        permit: Workspace,
        prepared: super::workers::PreparedCompletion,
    ) -> Result<Box<PendingPublication>, RuntimeError> {
        source_kernel::source_runtime::check_active(
            self.start.cancel,
            self.start.request.resource_policy.deadline_unix_ms,
        )
        .map_err(proof_state::classify)?;
        let _resources = permit.pool().enter();
        require_owner(self.start.owner, &self.start.request.case_id, &output)?;
        output
            .validate_binding(definition)
            .map_err(|error| match error {
                RuntimeError::Io(error) => proof_state::classify(error),
                error => error,
            })?;
        self.validate_inputs(definition, &output)?;
        for result in &output.target_results {
            if self.results.get(&result.target_id).is_some_and(|existing| {
                existing != result && existing.status != TargetStatus::NeedsEvidence
            }) {
                return Err(RuntimeError::InvalidOutput);
            }
        }
        let expected = *self
            .states
            .get(key)
            .ok_or(RuntimeError::InvalidDefinition)?;
        let inputs = definition
            .work
            .input_capability_versions
            .iter()
            .filter_map(|id| self.proofs.get(id).cloned())
            .collect::<Vec<_>>();
        let super::workers::PreparedCompletion {
            checkpoint,
            lineage,
        } = prepared;
        let capability_batch = self
            .capabilities
            .prepare_batch(&output.capabilities, &mut self.frontier)
            .map_err(publication_error)?;
        crate::postprocess_timing::measure("commitActivity", || {
            commit_success(
                &mut self.start,
                &self.target_control,
                &self.dag,
                key,
                expected,
                &mut output,
                &inputs,
                &checkpoint,
                lineage.as_ref(),
            )
        })?;
        drop(capability_batch);
        self.publishing.insert(key.to_owned());
        Ok(Box::new(PendingPublication {
            key: key.to_owned(),
            output,
            lineage: lineage
                .map(|prepared| prepared.into_projection())
                .transpose()?,
            permit,
        }))
    }

    pub(super) fn publish_output(
        &mut self,
        key: &str,
        output: ActivityOutput,
        ids: Vec<String>,
    ) -> Result<(), RuntimeError> {
        self.record_published_capabilities(key, &output.capabilities)?;
        self.frontier.prioritize(&ids);
        self.states.insert(key.into(), ActivityState::Succeeded);
        self.readiness.completed(key, ActivityState::Succeeded);
        for id in ids {
            self.proofs.insert(id, output.proof.clone());
        }
        if let Some(analysis) = output.analysis {
            self.analysis_results.insert(key.into(), analysis);
        }
        if let Some(native) = output.native {
            self.record_derived_consumers(&native)?;
            let capture = native.source_capture();
            let id = domain::structure::canonical_identity("source-capture-v1", capture)?;
            self.authorized_captures.insert(id, capture.clone());
            self.native_results.insert(key.into(), native);
        }
        if let Some(plan) = output.read_plan {
            self.read_plans.insert(key.into(), plan);
        }
        for result in output.target_results {
            self.results.insert(result.target_id.clone(), result);
        }
        self.proofs.insert(key.into(), output.proof);
        self.sample_window();
        Ok(())
    }
}

pub(super) struct PendingPublication {
    pub key: String,
    output: ActivityOutput,
    lineage: Option<evidence_lineage::RecoveredLineage>,
    permit: Workspace,
}

impl PendingPublication {
    pub(super) fn uses_private_archive(&self) -> bool {
        self.lineage
            .as_ref()
            .is_some_and(evidence_lineage::RecoveredLineage::uses_private_archive)
    }
}

impl<'case> Coordinator<'case> {
    pub(super) fn advance_publication(
        &mut self,
        pending: &mut Option<Box<PendingPublication>>,
        namespace_writer_outstanding: bool,
    ) -> Result<(bool, Option<Box<PendingInvestigation>>), RuntimeError> {
        use super::lineage_completion::{drain_page, PageAdvance};

        let publication = pending.as_mut().ok_or(RuntimeError::InvalidOutput)?;
        let _scope = publication.permit.pool().enter();
        if let Some(lineage) = &mut publication.lineage {
            match drain_page(
                &mut self.start,
                lineage,
                &mut self.projection,
                namespace_writer_outstanding,
            ) {
                Ok(
                    PageAdvance::Busy | PageAdvance::PrefetchPending | PageAdvance::WriterPending,
                ) => return Ok((false, None)),
                Ok(PageAdvance::Advanced) => return Ok((true, None)),
                Ok(PageAdvance::Complete) => {}
                Err(RuntimeError::Target(failure)) => {
                    let publication = pending.take().ok_or(RuntimeError::InvalidOutput)?;
                    self.withhold_output(&publication.key, failure);
                    return Ok((true, None));
                }
                Err(error) => return Err(error),
            }
        }
        let PendingPublication {
            key,
            output,
            lineage,
            permit,
        } = *pending.take().ok_or(RuntimeError::InvalidOutput)?;
        let investigation = if self.release_output(&key, output)? {
            lineage
                .and_then(evidence_lineage::RecoveredLineage::into_investigation)
                .map(|lineage| Box::new(PendingInvestigation::new(lineage, permit)))
        } else {
            None
        };
        Ok((true, investigation))
    }

    pub(super) fn withhold_output(&mut self, key: &str, failure: domain::structure::TargetFailure) {
        self.publishing.remove(key);
        self.states.insert(key.into(), ActivityState::Succeeded);
        self.readiness.completed(key, ActivityState::Blocked);
        self.target_control.completed(key);
        self.target_control.record_unavailable(key, failure);
    }

    pub(super) fn release_output(
        &mut self,
        key: &str,
        mut output: ActivityOutput,
    ) -> Result<bool, RuntimeError> {
        self.refresh_target_control()?;
        let definition = self.dag.get(key).ok_or(RuntimeError::InvalidDefinition)?;
        let guards = definition
            .work
            .input_capability_versions
            .iter()
            .filter_map(|id| self.proofs.get(id))
            .chain(std::iter::once(&output.proof))
            .map(|proof| proof.publication_guard())
            .collect::<Vec<_>>();
        let admission = (|| {
            super::persistence::require_running_owner(&self.start)?;
            for guard in &guards {
                guard.validate().map_err(proof_state::classify)?;
            }
            if self.start.cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(RuntimeError::cancelled(
                    domain::structure::CancellationScope::Run,
                ));
            }
            if !self.target_control.plan.needs(key) {
                return Err(RuntimeError::cancelled(
                    domain::structure::CancellationScope::Target,
                ));
            }
            Ok(())
        })();
        match admission {
            Ok(()) => {}
            Err(RuntimeError::Target(failure)) => {
                self.withhold_output(key, failure);
                return Ok(false);
            }
            Err(error) => return Err(error),
        };
        self.target_control
            .plan
            .retain_target_results(&mut output.target_results);
        let ids = self
            .capabilities
            .prepare_batch(&output.capabilities, &mut self.frontier)
            .map_err(publication_error)?
            .publish();
        self.publishing.remove(key);
        self.publish_output(key, output, ids)?;
        self.target_control.completed(key);
        Ok(true)
    }
}

pub(super) fn publication_error(error: FrontierError) -> RuntimeError {
    match error {
        FrontierError::CapacityExceeded {
            required, limit, ..
        } => RuntimeError::resource_limit(ResourceKind::ActiveWork, required as u64, limit as u64),
        FrontierError::CapacityOverflow { .. } => RuntimeError::Capacity,
        error => error.into(),
    }
}

pub(super) fn require_owner(
    owner: &RunOwner,
    case_id: &str,
    output: &ActivityOutput,
) -> Result<(), RuntimeError> {
    if output.proof.attempt().attempt_id != owner.attempt_id
        || output.proof.attempt().owner != owner.owner_id
        || output.proof.source_revision().case_id != case_id
    {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}

impl Coordinator<'_> {
    pub(super) fn validate_inputs(
        &self,
        definition: &ActivityDefinition,
        output: &ActivityOutput,
    ) -> Result<(), RuntimeError> {
        let Some(native) = &output.native else {
            if !self
                .authorized_captures
                .values()
                .any(|capture| &capture.source == output.proof.source_revision())
            {
                return Err(RuntimeError::InvalidOutput);
            }
            if definition.work.adapter_id == super::goal_requirements::input_adapter::ADAPTER {
                return super::goal_requirements::input_adapter::validate_inputs(
                    definition,
                    output
                        .analysis
                        .as_ref()
                        .ok_or(RuntimeError::InvalidOutput)?,
                    &self.capabilities,
                );
            }
            if output.analysis.is_some() && definition.subject.source().is_some() {
                let inputs = definition
                    .work
                    .input_capability_versions
                    .iter()
                    .map(|id| self.capabilities.get(id))
                    .collect::<Result<Vec<_>, _>>()?;
                for entry in &output.capabilities {
                    if !inputs.iter().flatten().any(|input| {
                        input.capability.view_id == entry.capability.view_id
                            && input.capability.coverage == entry.capability.coverage
                    }) {
                        return Err(RuntimeError::InvalidOutput);
                    }
                }
            }
            return Ok(());
        };
        if let super::NativeActivityResult::Namespace(result) = native {
            let id = domain::structure::canonical_identity("source-capture-v1", &result.capture)?;
            return if self.authorized_captures.get(&id) == Some(&result.capture) {
                Ok(())
            } else {
                Err(RuntimeError::InvalidOutput)
            };
        }
        for capture in definition.subject.captures() {
            let id = domain::structure::canonical_identity("source-capture-v1", capture)?;
            if self.authorized_captures.get(&id) != Some(capture) {
                return Err(RuntimeError::InvalidOutput);
            }
        }
        let parents: &[super::native_discovery::NativeInputBinding] = match native {
            super::NativeActivityResult::Catalog(_)
            | super::NativeActivityResult::PublishedCatalog(_) => return Ok(()),
            super::NativeActivityResult::Observation(result) => &result.inputs,
            super::NativeActivityResult::Derived(result) => &result.plan.parents,
            super::NativeActivityResult::Ceph(result) => result.inputs(),
            super::NativeActivityResult::UnlockedCatalog(result) => {
                std::slice::from_ref(&result.input)
            }
            super::NativeActivityResult::Namespace(_) => unreachable!("namespace was authorized"),
        };
        for parent in parents {
            let id = domain::structure::canonical_identity("source-capture-v1", &parent.capture)?;
            if self.authorized_captures.get(&id) != Some(&parent.capture)
                || self
                    .capabilities
                    .get(&parent.capability.id)?
                    .map(|entry| &entry.capability)
                    != Some(&parent.capability)
                || !definition
                    .work
                    .input_capability_versions
                    .contains(&parent.capability.id)
                || (native.is_derived_source()
                    && self
                        .proofs
                        .get(&parent.capability.id)
                        .is_none_or(|proof| proof.source_revision() != &parent.capture.source))
            {
                return Err(RuntimeError::InvalidOutput);
            }
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_success(
    start: &mut RuntimeStart<'_>,
    control: &super::target_control::RuntimeTargetControl,
    dag: &super::ActivityDag,
    key: &str,
    expected: ActivityState,
    output: &mut ActivityOutput,
    inputs: &[std::sync::Arc<super::ActivityProof>],
    checkpoint: &persistence_sqlite::repositories::RunCheckpoint,
    lineage: Option<&evidence_lineage::PreparedLineage>,
) -> Result<(), RuntimeError> {
    let guards = inputs
        .iter()
        .chain(std::iter::once(&output.proof))
        .map(|proof| proof.publication_guard())
        .collect::<Vec<_>>();
    let owner = start.owner;
    let request = start.request;
    let cancel = start.cancel;
    let outcome = source_kernel::source_runtime::SourcePublicationFence::with_case_guards(
        start.connection,
        guards.clone(),
        |connection| {
            connection.with_immediate_tx(|transaction| -> Result<(), RuntimeError> {
                require_owner(owner, &request.case_id, output)?;
                validate_publication_proofs(transaction, inputs, &output.proof)?;
                control.guard_publication(
                    transaction,
                    owner,
                    request,
                    dag,
                    key,
                    &mut output.target_results,
                )?;
                let checkpoint =
                    super::stored_output::with_target_results(checkpoint, &output.target_results)?;
                persist_receipt(transaction, owner, &output.proof)?;
                if let Some(native) = &output.native {
                    super::native_discovery::record_inventory(
                        transaction,
                        owner,
                        native,
                        output.proof.id(),
                        request.version_selection.storage(),
                    )?;
                }
                crate::postprocess_timing::measure("saveCheckpoint", || {
                    StructureRunRepo::new(transaction).save_checkpoint_in_transaction(
                        owner,
                        key,
                        &checkpoint,
                    )
                })?;
                super::lineage_completion::save_checkpoint(owner, transaction, key, lineage)?;
                StructureRunRepo::new(transaction).transition_activity_in_transaction(
                    owner,
                    RunActivityUpdate {
                        work_key: key,
                        expected,
                        next: ActivityState::Succeeded,
                        receipt: Some(output.proof.id()),
                        failure: None,
                    },
                )?;
                super::lineage_completion::stage(
                    owner,
                    transaction,
                    dag.get(key).ok_or(RuntimeError::InvalidDefinition)?,
                    output,
                    lineage,
                )?;
                if let Some(analysis) = &output.analysis {
                    analysis.publish_processing(transaction, owner)?;
                }
                require_owner(owner, &request.case_id, output)?;
                source_kernel::source_runtime::check_active(
                    cancel,
                    request.resource_policy.deadline_unix_ms,
                )
                .map_err(proof_state::classify)?;
                output.proof.validate().map_err(proof_state::classify)?;
                Ok(())
            })
        },
    );
    if let Err(error) = outcome {
        for guard in &guards {
            guard.validate().map_err(proof_state::classify)?;
        }
        return Err(match error {
            RuntimeError::Io(error) => proof_state::classify(error),
            error => error,
        });
    }
    Ok(())
}

fn validate_publication_proofs(
    transaction: &persistence_sqlite::CaseWriteTx<'_>,
    inputs: &[std::sync::Arc<ActivityProof>],
    output: &ActivityProof,
) -> Result<(), RuntimeError> {
    crate::postprocess_timing::measure("validateProofsInTx", || {
        for input in inputs {
            input.validate().map_err(proof_state::classify)?;
        }
        output.validate().map_err(proof_state::classify)
    })?;
    SourceRevisionRepo::new(transaction).require_current(output.source_revision())?;
    Ok(())
}

fn persist_receipt(
    transaction: &persistence_sqlite::CaseWriteTx<'_>,
    owner: &RunOwner,
    proof: &ActivityProof,
) -> Result<(), RuntimeError> {
    let receipt = match proof {
        ActivityProof::Range(proof) => StoredStructureReceipt::Range(proof.receipt().clone()),
        ActivityProof::Snapshot(proof) => StoredStructureReceipt::Snapshot(proof.receipt().clone()),
    };
    StructureReceiptRepo::new(transaction).insert_in_transaction(
        &StructureReceiptScope {
            owner: owner.clone(),
            source_revision: proof.source_revision().clone(),
        },
        &receipt,
    )?;
    Ok(())
}
