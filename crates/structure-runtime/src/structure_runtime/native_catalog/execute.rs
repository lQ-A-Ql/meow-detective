use domain::{CaseId, DataSourceId};
use import_core::catalog::build_native_catalog;
use import_core::catalog::resume_catalog_publication;
use import_core::catalog::CatalogBuildResult;
use import_core::catalog::CatalogInputPolicy;
use import_core::catalog::CatalogPublicationError;
use import_core::catalog::ImportEventSink;
use import_core::catalog::ImportProfiler;
use import_core::catalog::NativeCatalogError;
use import_core::catalog::NativeCatalogRequest;
use import_core::pipeline::ImportSetMemberConfig;
use import_core::pipeline::ImportSourceConfig;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::StructureRunRepo;

use super::super::{
    native_discovery::load_catalog_probe, ActivityDefinition, ActivityOutput, ExecutionContext,
    NativeActivityResult, RuntimeError,
};
use super::{definition::CatalogParameters, errors::catalog_error, NativeCatalogInput};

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
    context.check_active()?;
    let mut writer =
        persistence_sqlite::CaseWriteSession::open_existing(&context.case_root.join("app.db"))?;
    let owner = context.require_running_activity(&writer, activity)?;
    let run = StructureRunRepo::new(&writer)
        .get(&owner.key)?
        .ok_or(RuntimeError::LostOwner)?;
    if run.registration.job_id.as_deref() != Some(input.job_id.0.as_str()) {
        return Err(RuntimeError::LostOwner);
    }
    let result = catalog(
        &mut writer,
        input,
        &parameters,
        activity,
        context,
        import_events,
        profiler,
    );
    context.check_active()?;
    context.require_running_activity(&writer, activity)?;
    let result = result?;
    if result.capture != input.capture {
        return Err(RuntimeError::InvalidOutput);
    }
    let scope = source_kernel::source_runtime::acquire_published_scope(
        context.case_root,
        &result.capture.source,
    )
    .map_err(super::super::proof_state::classify)?;
    context.native_snapshot(activity, scope, NativeActivityResult::Catalog(result))
}

fn catalog(
    writer: &mut persistence_sqlite::CaseWriteSession,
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
        return resume_catalog_publication(
            writer,
            context.case_root,
            &input.capture,
            &input.job_id,
            context.cancel,
        )
        .map_err(catalog_error);
    }
    let source = sources
        .find_by_case(&CaseId(context.request.case_id.clone()))?
        .into_iter()
        .find(|source| source.id == id)
        .ok_or(NativeCatalogError::SourceIdentity)
        .map_err(catalog_error)?;
    let config = catalog_config(input, parameters, activity, context)?;
    let validate_publication = |connection: &persistence_sqlite::CaseWriteTx<'_>| {
        for proof in context.input_proofs.values() {
            proof
                .validate()
                .map_err(|_| CatalogPublicationError::SourceChanged)?;
        }
        context
            .require_running_activity(&connection, activity)
            .map(|_| ())
            .map_err(|_| CatalogPublicationError::LostOwner)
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
        deadline_unix_ms: context.request.resource_policy.deadline_unix_ms,
        max_workers: Some(
            import_core::catalog::resolve_import_worker_count(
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
