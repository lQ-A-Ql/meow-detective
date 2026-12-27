use persistence_sqlite::CaseReadAccess;
use std::sync::{atomic::Ordering, Arc};

use crate::structure_runtime::{
    frontier::CapabilityEntry, run_validated, source_scope_id, ExecutableRegistry, RuntimeStart,
};
use domain::structure::{RunState, SourceCaptureRef, StructureRequest, StructureSubmission};

use super::{StructureRunExecution, StructureRunServiceError, ValidatedRun};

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
    run: &ValidatedRun,
) -> Result<PreparedContent, StructureRunServiceError> {
    let submission = &run.submission;
    let scope_id = source_scope_id(&request)?;
    let mut seeds = super::input_seeds::prepare(execution, &request, submission, &scope_id)?;
    let mut registry = super::production_registry::build(execution, run, &request.source_scope)?;
    execution.capabilities.configure(
        execution.connection.read(),
        &request,
        &mut registry,
        &mut seeds,
    )?;
    Ok(PreparedContent {
        request,
        seeds,
        registry,
    })
}

pub(super) fn execute(
    execution: &mut StructureRunExecution<'_>,
    content: PreparedContent,
    run: &ValidatedRun,
    resources: Arc<crate::structure_runtime::run_resources::RunResources>,
) -> Result<RunState, StructureRunServiceError> {
    let report = run_validated(
        RuntimeStart {
            connection: &mut *execution.connection,
            case_root: execution.case_root,
            request: &content.request,
            submission: &run.submission,
            registry: &content.registry,
            owner: execution.owner,
            cancel: execution.cancel,
        },
        content.seeds,
        vec![],
        resources,
        persistence_sqlite::repositories::ProjectionSession::DEFAULT_LEASE_MS,
    )?;
    super::completion::commit_report(
        execution.connection,
        execution.owner,
        &run.submission,
        &report,
        execution.cancel.load(Ordering::Acquire),
    )
}
