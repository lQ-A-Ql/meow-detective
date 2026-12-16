use std::{
    collections::BTreeMap,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    CapabilityIntegrity, RunOwner, StructureRequest, TargetCoverage, TargetResult,
};
use persistence_sqlite::CaseReadAccess;
use source_kernel::source_runtime::verification::VerificationBatch;

use super::{
    frontier::CapabilityEntry, ActivityDefinition, ActivityProof, NativeActivityResult,
    RuntimeError,
};

pub struct ExecutionContext<'a> {
    pub connection: persistence_sqlite::CaseReadView<'a>,
    pub case_root: &'a Path,
    pub request: &'a StructureRequest,
    pub owner: &'a RunOwner,
    pub batch: &'a VerificationBatch,
    pub input_proofs: &'a BTreeMap<String, Arc<ActivityProof>>,
    pub cancel: &'a Arc<AtomicBool>,
    pub resources: &'a super::run_resources::RunResources,
    pub consumers: &'a super::target_control::ActivityConsumers,
}

impl<'a> ExecutionContext<'a> {
    pub(super) fn check_active(&self) -> Result<(), RuntimeError> {
        source_kernel::source_runtime::range_view::check_active(
            self.cancel,
            self.request.resource_policy.deadline_unix_ms,
        )
        .map_err(super::proof_state::classify)
    }

    pub fn require_running_activity(
        &self,
        connection: &(impl CaseReadAccess + ?Sized),
        activity: &ActivityDefinition,
    ) -> Result<&'a RunOwner, RuntimeError> {
        super::persistence::require_running_activity(connection, self, activity)
    }
}

pub struct ActivityOutput {
    pub proof: Arc<ActivityProof>,
    pub capabilities: Vec<CapabilityEntry>,
    pub target_results: Vec<TargetResult>,
    pub analysis: Option<super::LayerAnalysisResult>,
    pub native: Option<NativeActivityResult>,
    pub read_plan: Option<domain::structure::ReadOperationPlan>,
}

impl ActivityOutput {
    pub fn validate(&self, activity: &ActivityDefinition) -> Result<(), RuntimeError> {
        for entry in &self.capabilities {
            entry.validate()?;
        }
        self.validate_binding(activity)
    }

    pub(super) fn validate_binding(
        &self,
        activity: &ActivityDefinition,
    ) -> Result<(), RuntimeError> {
        activity.validate()?;
        self.proof.validate()?;
        if self.analysis.is_some() && self.native.is_some() {
            return Err(RuntimeError::InvalidOutput);
        }
        if let ActivityProof::Snapshot(proof) = self.proof.as_ref() {
            if self.analysis.is_none() && self.native.is_none() {
                return Err(RuntimeError::InvalidOutput);
            }
            if proof.receipt().target_id
                != activity
                    .subject
                    .identity()
                    .map_err(|_| RuntimeError::InvalidOutput)?
                || proof.receipt().input_capability_ids != activity.work.input_capability_versions
                || proof.receipt().verifier_id != activity.work.adapter_id
                || proof.receipt().policy_version != activity.work.policy_version
            {
                return Err(RuntimeError::InvalidOutput);
            }
        }
        if let Some(native) = &self.native {
            let ActivityProof::Snapshot(proof) = self.proof.as_ref() else {
                return Err(RuntimeError::InvalidOutput);
            };
            let namespace = matches!(native, NativeActivityResult::Namespace(_));
            if self.read_plan.is_some()
                || (namespace && activity.subject.target().is_none())
                || (!namespace
                    && (activity.subject.source().is_none() || !self.target_results.is_empty()))
            {
                return Err(RuntimeError::InvalidOutput);
            }
            for entry in &self.capabilities {
                if entry.scope_id != activity.scope_id {
                    return Err(RuntimeError::InvalidOutput);
                }
            }
            native.validate_binding(activity, &self.capabilities, &self.target_results, proof)?;
            return Ok(());
        }
        if let Some(analysis) = &self.analysis {
            self.validate_analysis(activity, analysis)?;
        }
        if let Some(capture) = activity.subject.source() {
            if self.analysis.is_none()
                || !self.target_results.is_empty()
                || self.read_plan.is_some()
                || self.proof.source_revision() != &capture.source
            {
                return Err(RuntimeError::InvalidOutput);
            }
            if activity.work.adapter_id == super::goal_requirements::input_adapter::ADAPTER {
                return super::goal_requirements::input_adapter::validate_output(
                    activity,
                    self.analysis.as_ref().ok_or(RuntimeError::InvalidOutput)?,
                    &self.capabilities,
                );
            }
            for entry in &self.capabilities {
                if entry.scope_id != activity.scope_id
                    || entry.capability.revision != capture.source.revision
                    || entry.capability.kind != domain::structure::CapabilityKind::Namespace
                    || !matches!(&entry.capability.integrity,
                        CapabilityIntegrity::NativeVerified { verifier_id, witness_sha256 }
                            if verifier_id == &activity.work.adapter_id
                                && witness_sha256 == self.proof.output_sha256())
                    || !matches!(&entry.capability.coverage,
                        TargetCoverage::Namespace(coverage) if coverage.pages.is_empty())
                {
                    return Err(RuntimeError::InvalidOutput);
                }
            }
            return Ok(());
        }
        self.validate_target(activity)
    }

    fn validate_analysis(
        &self,
        activity: &ActivityDefinition,
        analysis: &super::LayerAnalysisResult,
    ) -> Result<(), RuntimeError> {
        let ActivityProof::Snapshot(proof) = self.proof.as_ref() else {
            return Err(RuntimeError::InvalidOutput);
        };
        let bytes = serde_json::to_vec(&analysis.details)?;
        if analysis.receipt != *proof.receipt()
            || analysis.source_revision != proof.receipt().source_revision
            || infrastructure::hashing::sha256_bytes(&bytes) != proof.receipt().output_sha256
            || analysis.profile_id != activity.work.adapter_id
            || analysis.storage.receipt_id != proof.receipt().id
            || analysis.storage.source_id != analysis.source_revision.source_id
            || analysis.storage.output_sha256 != proof.receipt().output_sha256
            || analysis.storage.generation_name
                != format!("analysis-results/{}", proof.receipt().id)
        {
            return Err(RuntimeError::InvalidOutput);
        }
        analysis.processing_complete().map(|_| ())
    }

    fn validate_target(&self, activity: &ActivityDefinition) -> Result<(), RuntimeError> {
        let receipt_id = self.proof.id();
        let target = activity
            .subject
            .target()
            .ok_or(RuntimeError::InvalidOutput)?;
        let requested = activity
            .requested_coverage
            .as_ref()
            .ok_or(RuntimeError::InvalidOutput)?;
        let target_id = target.identity().map_err(|_| RuntimeError::InvalidOutput)?;
        if let Some(plan) = &self.read_plan {
            super::read_plan_proof::validate(plan, activity, &self.proof)?;
        }
        for entry in &self.capabilities {
            if entry.scope_id != activity.scope_id
                || entry.capability.target_id != target_id
                || entry.capability.view_id != target.view_id()
                || !same_request(requested, &entry.capability.coverage)
            {
                return Err(RuntimeError::InvalidOutput);
            }
            if let CapabilityIntegrity::ContentVerified { content_sha256, .. } =
                &entry.capability.integrity
            {
                if content_sha256 != self.proof.output_sha256()
                    || self.proof.read_receipt().is_none()
                {
                    return Err(RuntimeError::InvalidOutput);
                }
            }
            validate_byte_proof(&entry.capability.coverage, &self.proof)?;
        }
        for result in &self.target_results {
            result.validate().map_err(|_| RuntimeError::InvalidOutput)?;
            if result.target_id != target_id
                || result.evidence_ids != std::collections::BTreeSet::from([receipt_id.to_owned()])
                || result.required_capabilities != activity.required_capabilities
                || !same_request(requested, &result.coverage)
            {
                return Err(RuntimeError::InvalidOutput);
            }
            validate_byte_proof(&result.coverage, &self.proof)?;
            if matches!(self.proof.as_ref(), ActivityProof::Snapshot(_)) {
                validate_summary_page(&result.coverage, self.proof.output_sha256())?;
            }
        }
        if self.capabilities.is_empty() && self.target_results.is_empty() {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(())
    }
}

fn validate_summary_page(
    coverage: &TargetCoverage,
    output_sha256: &str,
) -> Result<(), RuntimeError> {
    let TargetCoverage::Namespace(namespace) = coverage else {
        return Err(RuntimeError::InvalidOutput);
    };
    let [page] = namespace.pages.as_slice() else {
        return Err(RuntimeError::InvalidOutput);
    };
    if page.input_cursor.is_some()
        || page.first_ordinal != 0
        || page.object_count != 1
        || !page.verified
        || page.page_sha256 != output_sha256
        || !matches!(&page.end, domain::structure::NamespacePageEnd::Eof { witness_sha256 } if witness_sha256 == output_sha256)
    {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}

fn same_request(expected: &TargetCoverage, actual: &TargetCoverage) -> bool {
    match (expected, actual) {
        (TargetCoverage::Bytes(left), TargetCoverage::Bytes(right)) => {
            left.target_size == right.target_size && left.requested == right.requested
        }
        (TargetCoverage::Namespace(left), TargetCoverage::Namespace(right)) => {
            left.context == right.context
                && left.root_id == right.root_id
                && left.query_sha256 == right.query_sha256
                && left.ordering_id == right.ordering_id
        }
        (TargetCoverage::Keys(left), TargetCoverage::Keys(right)) => {
            left.context == right.context
                && left.requested == right.requested
                && left.ordering == right.ordering
        }
        (TargetCoverage::Events(left), TargetCoverage::Events(right)) => {
            left.context == right.context
                && left.requested == right.requested
                && left.sequence_domain == right.sequence_domain
                && left.native_ordering_id == right.native_ordering_id
                && left.ordering == right.ordering
                && left.event_clock == right.event_clock
                && left.observation_clock == right.observation_clock
                && left.receipt_clock == right.receipt_clock
        }
        (TargetCoverage::Runtime(left), TargetCoverage::Runtime(right)) => {
            left.context == right.context
                && left.snapshot_id == right.snapshot_id
                && left.requested == right.requested
        }
        _ => false,
    }
}

fn validate_byte_proof(
    coverage: &TargetCoverage,
    proof: &ActivityProof,
) -> Result<(), RuntimeError> {
    if let TargetCoverage::Bytes(bytes) = coverage {
        let receipt = proof.read_receipt().ok_or(RuntimeError::InvalidOutput)?;
        if bytes.target_size != receipt.ranges.target_size()
            || !bytes.native_holes.is_empty()
            || bytes.verified.iter().any(|verified| {
                !receipt
                    .ranges
                    .ranges()
                    .iter()
                    .any(|range| range.start() <= verified.start() && range.end() >= verified.end())
            })
        {
            return Err(RuntimeError::InvalidOutput);
        }
    }
    Ok(())
}
