use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use domain::structure::{RunState, SourceCaptureRef, StructureRequest, StructureSubmission};
use source_kernel::source_runtime::read_scope::SourceReadScope;
use source_reconstruction::structure_runtime::{
    frontier::CapabilityEntry, registered_registry, registered_source_seed, run, source_scope_id,
    RuntimeStart,
};

use super::{StructureRunExecution, StructureRunServiceError};

pub(super) struct PreparedContent {
    request: StructureRequest,
    seeds: Vec<CapabilityEntry>,
    scopes: BTreeMap<String, SourceReadScope>,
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
) -> Result<PreparedContent, StructureRunServiceError> {
    let scope_id = source_scope_id(&request)?;
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| registered_source_seed(execution.connection, capture, &scope_id))
        .collect::<Result<Vec<_>, _>>()?;
    validate_targets(&request, &seeds)?;
    let scopes =
        super::completion::capture_scopes(execution.connection, execution.case_root, &request)?;
    Ok(PreparedContent {
        request,
        seeds,
        scopes,
    })
}

pub(super) fn execute(
    execution: &StructureRunExecution<'_>,
    content: PreparedContent,
) -> Result<RunState, StructureRunServiceError> {
    let registry = registered_registry()?;
    let activity_run_id = execution.owner.activity_run_id()?;
    let report = run(
        RuntimeStart {
            connection: execution.connection,
            case_root: execution.case_root,
            request: &content.request,
            registry: &registry,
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
        execution.owner,
        &content.scopes,
        &report,
        execution.cancel.load(Ordering::Acquire),
    )
}

fn validate_targets(
    request: &StructureRequest,
    seeds: &[CapabilityEntry],
) -> Result<(), StructureRunServiceError> {
    for target in &request.targets {
        let domain::structure::TargetSelector::Block { view_id, range } = target else {
            return Err(StructureRunServiceError::UnsupportedOperation);
        };
        let coverage = seeds
            .iter()
            .find(|seed| seed.capability.view_id == *view_id)
            .and_then(|seed| match &seed.capability.coverage {
                domain::structure::TargetCoverage::Bytes(coverage) => Some(coverage),
                _ => None,
            })
            .ok_or(StructureRunServiceError::InvalidRequest)?;
        range
            .validate(coverage.target_size)
            .map_err(|_| StructureRunServiceError::InvalidRequest)?;
    }
    Ok(())
}
