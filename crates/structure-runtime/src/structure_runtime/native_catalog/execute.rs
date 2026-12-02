use std::sync::Arc;

use domain::{structure::StructureAttemptRef, CaseId, DataSourceId};
use import_core::import_pipeline::{ImportEventSink, ImportProfiler};
use import_core::import_precheck::{ImportSetMemberConfig, ImportSourceConfig};
use import_core::native_catalog_service::{
    build_native_catalog, published_catalog_result, CatalogBuildResult, CatalogInputPolicy,
    NativeCatalogError, NativeCatalogRequest,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, structure_run_repo::StructureRunRepo,
};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisSession;

use super::super::{
    native_discovery::load_catalog_probe, ActivityDefinition, ActivityOutput, ActivityProof,
    ExecutionContext, NativeActivityResult, RuntimeError,
};
use super::{
    capability::catalog_capabilities, definition::CatalogParameters, errors::catalog_error,
    NativeCatalogInput,
};

pub(super) fn execute(
    input: &NativeCatalogInput,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    import_events: Option<&dyn ImportEventSink>,
    profiler: Option<&ImportProfiler>,
) -> Result<ActivityOutput, RuntimeError> {
    let parameters: CatalogParameters = serde_json::from_value(activity.parameters.clone())
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    if activity.subject.source() != Some(&input.capture)
        || parameters.input.capture != input.capture
        || parameters.input.capability.revision != input.capture.source.revision
        || parameters.input_ids() != activity.work.input_capability_versions
        || parameters.max_import_workers != input.max_import_workers
        || (!context.request.source_scope.contains(&input.capture)
            && !context
                .input_proofs
                .values()
                .any(|proof| proof.source_revision() == &input.capture.source))
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    check_active(context)?;
    let writer = persistence_sqlite::open_existing(&context.case_root.join("app.db"))?;
    let owner = context.require_running_activity(&writer, activity)?;
    let run = StructureRunRepo::new(&writer)
        .get(&owner.key)?
        .ok_or(RuntimeError::LostOwner)?;
    if run.registration.job_id.as_deref() != Some(input.job_id.0.as_str()) {
        return Err(RuntimeError::LostOwner);
    }
    let result = catalog(
        &writer,
        input,
        &parameters,
        activity,
        context,
        import_events,
        profiler,
    );
    check_active(context)?;
    context.require_running_activity(&writer, activity)?;
    let result = result?;
    if result.capture != input.capture {
        return Err(RuntimeError::InvalidOutput);
    }
    let payload = serde_json::to_value(&result).map_err(|_| RuntimeError::InvalidOutput)?;
    if serde_json::to_vec(&payload)
        .map_err(|_| RuntimeError::InvalidOutput)?
        .len() as u64
        > context.request.resource_policy.page_bytes
    {
        return Err(RuntimeError::Capacity);
    }
    let proof = SnapshotAnalysisSession::acquire(
        context.case_root,
        &result.capture.source,
        activity
            .subject
            .identity()
            .map_err(|_| RuntimeError::InvalidDefinition)?,
        activity.work.input_capability_versions.clone(),
        StructureAttemptRef {
            attempt_id: context.owner.attempt_id.clone(),
            owner: context.owner.owner_id.clone(),
        },
        activity.work.adapter_id.clone(),
        activity.work.policy_version.clone(),
    )
    .map_err(super::super::proof_state::classify)?
    .seal(&payload)
    .map_err(super::super::proof_state::classify)?;
    let capabilities = catalog_capabilities(&result, &activity.scope_id, &proof)?;
    let proof = Arc::new(ActivityProof::Snapshot(Box::new(proof)));
    Ok(ActivityOutput {
        proof,
        capabilities,
        target_results: vec![],
        analysis: None,
        read_plan: None,
        native: Some(NativeActivityResult::Catalog(result)),
    })
}

fn catalog(
    writer: &rusqlite::Connection,
    input: &NativeCatalogInput,
    parameters: &CatalogParameters,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    import_events: Option<&dyn ImportEventSink>,
    profiler: Option<&ImportProfiler>,
) -> Result<CatalogBuildResult, RuntimeError> {
    let id = DataSourceId(input.capture.source.source_id.clone());
    let sources = DataSourceRepo::new(writer);
    let storage = sources
        .find_storage(&id)?
        .ok_or(NativeCatalogError::SourceIdentity)
        .map_err(catalog_error)?;
    if matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return published_catalog_result(writer, context.case_root, &input.capture, context.cancel)
            .map_err(catalog_error);
    }
    let source = sources
        .find_by_case(&CaseId(context.request.case_id.clone()))?
        .into_iter()
        .find(|source| source.id == id)
        .ok_or(NativeCatalogError::SourceIdentity)
        .map_err(catalog_error)?;
    let config = catalog_config(input, parameters, activity, context)?;
    let validate_publication = |connection: &rusqlite::Connection| {
        for proof in context.input_proofs.values() {
            proof
                .validate()
                .map_err(transport::CommandError::from_service_error)?;
        }
        context
            .require_running_activity(connection, activity)
            .map(|_| ())
            .map_err(transport::CommandError::from_service_error)
    };
    build_native_catalog(NativeCatalogRequest {
        connection: writer,
        case_id: &CaseId(context.request.case_id.clone()),
        case_root: context.case_root,
        source: &source,
        job_id: &input.job_id,
        import_config: config,
        input_policy: match source.kind {
            domain::DataSourceKind::Raw
            | domain::DataSourceKind::E01
            | domain::DataSourceKind::NestedRange => {
                CatalogInputPolicy::Frozen(input.capture.clone())
            }
            _ => CatalogInputPolicy::Observe(input.capture.acquisition_id.clone()),
        },
        cancel: context.cancel,
        max_workers: Some(
            import_core::import_scheduler::resolve_import_worker_count(
                parameters
                    .max_import_workers
                    .map(|workers| workers as usize),
            )
            .min(context.request.resource_policy.cpu as usize),
        ),
        event_sink: import_events,
        profiler,
        validate_publication: Some(&validate_publication),
    })
    .map_err(catalog_error)
}

fn catalog_config(
    input: &NativeCatalogInput,
    parameters: &CatalogParameters,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<ImportSourceConfig, RuntimeError> {
    let mut config = input.import_config.clone();
    let Some(prepared) = load_catalog_probe(&parameters.input, activity, context)? else {
        if !parameters.parents.is_empty()
            || context
                .input_proofs
                .contains_key(&parameters.input.capability.id)
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        return Ok(config);
    };
    config.prepared_probe = Some(prepared.probe);
    if let Some(plan) = prepared.collection_plan {
        let index = prepared.member_index.ok_or(RuntimeError::InvalidOutput)?;
        let import_set_id = config.import_set.as_ref().map_or_else(
            || input.capture.acquisition_id.0.clone(),
            |member| member.import_set_id.clone(),
        );
        config.import_set = Some(ImportSetMemberConfig {
            import_set_id,
            member_index: index.try_into().map_err(|_| RuntimeError::Capacity)?,
            member_count: parameters
                .parents
                .len()
                .try_into()
                .map_err(|_| RuntimeError::Capacity)?,
        });
        config.collection_plan = Some(plan);
    }
    Ok(config)
}

fn check_active(context: &ExecutionContext<'_>) -> Result<(), RuntimeError> {
    source_kernel::source_runtime::range_view::check_active(
        context.cancel,
        context.request.resource_policy.deadline_unix_ms,
    )
    .map_err(super::super::proof_state::classify)
}
