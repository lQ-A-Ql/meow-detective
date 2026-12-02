use std::sync::atomic::Ordering;

use crate::structure_runtime::{
    frontier::CapabilityEntry, run, source_scope_id, ExecutableRegistry, RuntimeStart,
};
use domain::structure::{RunState, SourceCaptureRef, StructureRequest, StructureSubmission};

use super::{StructureRunExecution, StructureRunServiceError};

pub(super) struct PreparedContent {
    request: StructureRequest,
    seeds: Vec<CapabilityEntry>,
    registry: ExecutableRegistry,
}

pub(super) fn request(
    submission: &StructureSubmission,
    captures: Vec<SourceCaptureRef>,
) -> StructureRequest {
    StructureRequest {
        case_id: submission.case_id.clone(),
        source_scope: captures,
        targets: submission.targets.clone(),
        version_selection: submission.version_selection.clone(),
        goals: submission.goals.clone(),
        analysis_profiles: submission.analysis_profiles.clone(),
        resource_policy: submission.resource_policy.clone(),
        adapter_hints: submission.adapter_hints.clone(),
    }
}

pub(super) fn prepare(
    execution: &StructureRunExecution<'_>,
    request: StructureRequest,
    submission: &StructureSubmission,
) -> Result<PreparedContent, StructureRunServiceError> {
    let scope_id = source_scope_id(&request)?;
    let mut seeds = super::input_seeds::prepare(execution, &request, submission, &scope_id)?;
    let mut registry =
        super::production_registry::build(execution, submission, &request.source_scope)?;
    execution
        .capabilities
        .configure(execution.connection, &request, &mut registry, &mut seeds)?;
    Ok(PreparedContent {
        request,
        seeds,
        registry,
    })
}

pub(super) fn execute(
    execution: &StructureRunExecution<'_>,
    content: PreparedContent,
) -> Result<RunState, StructureRunServiceError> {
    let activity_run_id = execution.owner.activity_run_id()?;
    let report = run(
        RuntimeStart {
            connection: execution.connection,
            case_root: execution.case_root,
            request: &content.request,
            registry: &content.registry,
            run_id: &activity_run_id,
            attempt_id: &execution.owner.attempt_id,
            owner_id: &execution.owner.owner_id,
            cancel: execution.cancel,
        },
        content.seeds,
        vec![],
    )?;
    super::completion::commit_report(
        execution.connection,
        execution.case_root,
        execution.owner,
        &report,
        execution.cancel.load(Ordering::Acquire),
    )
}
