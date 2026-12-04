use std::{collections::BTreeSet, sync::Arc};

use domain::structure::{
    canonical_identity, canonical_identity_digest, CapabilityIntegrity, CapabilityKind,
    CapabilityRef, SourceCaptureRef, StructureAttemptRef, TargetCoverage,
};
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisSession;

use super::super::super::{
    analysis_pages::GuestInputPage, frontier::CapabilityEntry, ActivityDefinition, ActivityOutput,
    ActivityProof, ExecutionContext, LayerAnalysisResult, RuntimeError,
};
use super::definition::Parameters;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::structure_runtime) struct Payload {
    pub capture: SourceCaptureRef,
    pub input: CapabilityRef,
    pub entries: Vec<CapabilityEntry>,
    pub guest_page: Option<GuestInputPage>,
}

pub(super) fn execute(
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<ActivityOutput, RuntimeError> {
    let parameters = parameters(activity, context)?;
    context.require_running_activity(context.connection, activity)?;
    let entries = entries(activity, context, &parameters)?;
    let payload = serde_json::to_value(Payload {
        capture: parameters.capture.clone(),
        input: parameters.input,
        entries: entries.clone(),
        guest_page: parameters.guest_page,
    })
    .map_err(|_| RuntimeError::InvalidOutput)?;
    super::super::super::analysis::validate_output_budget(
        &payload,
        context.request.resource_policy.page_bytes,
    )?;
    let proof = SnapshotAnalysisSession::acquire_for_scope(
        context
            .resources
            .analysis_scope(context.case_root, &parameters.capture.source)
            .map_err(super::super::super::proof_state::classify)?,
        activity
            .subject
            .identity()
            .map_err(|_| RuntimeError::InvalidDefinition)?,
        activity.work.input_capability_versions.clone(),
        StructureAttemptRef {
            attempt_id: context.owner.attempt_id.clone(),
            owner: context.owner.owner_id.clone(),
        },
        super::ADAPTER.into(),
        activity.work.policy_version.clone(),
    )
    .map_err(super::super::super::proof_state::classify)?
    .seal(&payload)
    .map_err(super::super::super::proof_state::classify)?;
    let storage = persistence_source::analysis_results::write_analysis_result(
        context.case_root,
        proof.receipt(),
        &payload,
    )?;
    context.require_running_activity(context.connection, activity)?;
    Ok(ActivityOutput {
        analysis: Some(LayerAnalysisResult {
            profile_id: super::ADAPTER.into(),
            source_revision: parameters.capture.source,
            details: payload,
            receipt: proof.receipt().clone(),
            storage,
        }),
        proof: Arc::new(ActivityProof::Snapshot(Box::new(proof))),
        capabilities: entries,
        target_results: vec![],
        native: None,
        read_plan: None,
    })
}

pub(in crate::structure_runtime) fn validate_output(
    activity: &ActivityDefinition,
    analysis: &LayerAnalysisResult,
    capabilities: &[CapabilityEntry],
) -> Result<(), RuntimeError> {
    let payload: Payload = serde_json::from_value(analysis.details.clone())
        .map_err(|_| RuntimeError::InvalidOutput)?;
    let parameters: Parameters = serde_json::from_value(activity.parameters.clone())
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    if activity.subject.source() != Some(&payload.capture)
        || payload.capture != parameters.capture
        || payload.input != parameters.input
        || payload.guest_page != parameters.guest_page
        || capabilities != payload.entries
        || analysis.source_revision != payload.capture.source
        || activity.work.input_capability_versions != BTreeSet::from([payload.input.id])
    {
        return Err(RuntimeError::InvalidOutput);
    }
    if let Some(page) = &parameters.guest_page {
        if capabilities != guest_entries(activity, &parameters, page)? {
            return Err(RuntimeError::InvalidOutput);
        }
    }
    for entry in capabilities {
        if entry.scope_id != activity.scope_id
            || entry.capability.revision != payload.capture.source.revision
            || entry.capability.integrity != CapabilityIntegrity::Observed
        {
            return Err(RuntimeError::InvalidOutput);
        }
    }
    Ok(())
}

pub(in crate::structure_runtime) fn validate_inputs(
    activity: &ActivityDefinition,
    analysis: &LayerAnalysisResult,
    capabilities: &super::super::super::frontier::CapabilityIndex,
) -> Result<(), RuntimeError> {
    let parameters: Parameters = serde_json::from_value(activity.parameters.clone())
        .map_err(|_| RuntimeError::InvalidOutput)?;
    if analysis.profile_id != super::ADAPTER
        || capabilities
            .get(&parameters.input.id)?
            .map(|entry| &entry.capability)
            != Some(&parameters.input)
    {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}

pub(super) fn restore(
    activity: &ActivityDefinition,
    output: &ActivityOutput,
    context: &ExecutionContext<'_>,
) -> Result<(), RuntimeError> {
    let parameters = parameters(activity, context)?;
    if entries(activity, context, &parameters)? != output.capabilities {
        return Err(RuntimeError::InvalidOutput);
    }
    validate_output(
        activity,
        output
            .analysis
            .as_ref()
            .ok_or(RuntimeError::InvalidOutput)?,
        &output.capabilities,
    )
}

fn parameters(
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<Parameters, RuntimeError> {
    let parameters: Parameters = serde_json::from_value(activity.parameters.clone())
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    if parameters.profiles != context.request.analysis_profiles
        || parameters.capture.source.case_id != context.request.case_id
        || activity.subject.source() != Some(&parameters.capture)
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    match context.input_proofs.get(&parameters.input.id) {
        Some(proof) => {
            proof
                .validate()
                .map_err(super::super::super::proof_state::classify)?;
            if proof.source_revision() != &parameters.capture.source {
                return Err(RuntimeError::InvalidOutput);
            }
        }
        None => {
            let TargetCoverage::Namespace(coverage) = &parameters.input.coverage else {
                return Err(RuntimeError::InvalidOutput);
            };
            if !context.request.source_scope.contains(&parameters.capture)
                || parameters.input.integrity != CapabilityIntegrity::Observed
                || coverage.context.version.native_value
                    != super::super::super::analysis::generation_identity(
                        context.connection,
                        context.case_root,
                        &parameters.capture.source,
                    )?
            {
                return Err(RuntimeError::InvalidOutput);
            }
        }
    }
    Ok(parameters)
}

fn entries(
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    parameters: &Parameters,
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    if let Some(page) = &parameters.guest_page {
        return guest_entries(activity, parameters, page);
    }
    let plan =
        super::super::validate_analysis_profiles(&context.request.goals, &parameters.profiles)?;
    super::super::seeds::seeds_for_capture(
        context.connection,
        context.case_root,
        context.request,
        &parameters.capture,
        &plan.layers,
        Some(&parameters.input),
    )
}

fn guest_entries(
    activity: &ActivityDefinition,
    parameters: &Parameters,
    page: &GuestInputPage,
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    let TargetCoverage::Namespace(mut coverage) = parameters.input.coverage.clone() else {
        return Err(RuntimeError::InvalidDefinition);
    };
    coverage.query_sha256 = canonical_identity_digest("guest-linux-input-page-v1", page)?;
    let namespace = CapabilityEntry {
        capability: CapabilityRef::new(
            parameters.input.target_id.clone(),
            parameters.input.view_id.clone(),
            CapabilityKind::Namespace,
            parameters.capture.source.revision,
            CapabilityIntegrity::Observed,
            TargetCoverage::Namespace(coverage),
        )
        .map_err(|_| RuntimeError::InvalidOutput)?,
        scope_id: activity.scope_id.clone(),
        native_roles: BTreeSet::from([
            "guest-linux-artifacts".into(),
            format!("guest-linux-artifacts:{}", parameters.input.view_id),
            super::GUEST_PAGE_ROLE.into(),
            canonical_identity("registered-derived-capture-v1", &parameters.capture)?,
        ]),
    };
    Ok(std::iter::once(namespace)
        .chain(
            page.candidates
                .entries
                .iter()
                .map(|input| input.entry.clone()),
        )
        .collect())
}
