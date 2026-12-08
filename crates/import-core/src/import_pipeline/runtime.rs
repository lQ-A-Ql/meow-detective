use super::context::ImportJobContext;
use chrono::Utc;
use persistence_sqlite::repositories::storage_control_repo::{
    StorageControlRepo, StorageOperationState,
};
use transport::CommandError;

pub(super) fn source_needs_initial_view(
    conn: &rusqlite::Connection,
    source: &domain::DataSourceId,
) -> Result<bool, CommandError> {
    Ok(
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(conn)
            .find_storage(source)
            .map_err(CommandError::from_typed_service_error)?
            .is_some_and(|storage| matches!(storage.import_state.as_str(), "pending" | "frozen")),
    )
}

pub(crate) fn validate_current(
    conn: &rusqlite::Connection,
    runtime: Option<&evidence_access::source_runtime::SourceRuntime>,
) -> Result<(), CommandError> {
    if let Some(runtime) = runtime {
        super::source_revision::require_current(conn, runtime.identity())?;
        runtime
            .publication_lease()
            .validate()
            .map_err(CommandError::from_typed_service_error)?;
    }
    Ok(())
}

pub(crate) fn record_failure(
    ctx: &ImportJobContext<'_>,
    ds: &domain::DataSource,
    error: &CommandError,
) -> Result<(), CommandError> {
    let lease = ctx.runtime.as_ref().map(|r| r.publication_lease());
    let owns_source = lease
        .as_ref()
        .is_none_or(|lease| lease.owns_failure_state());
    let _fence = lease
        .as_ref()
        .filter(|_| owns_source)
        .map(|lease| lease.failure_fence_connection(ctx.conn));
    record_source_failure(
        ctx.conn,
        ctx.case_id,
        &ds.id,
        ctx.job_id,
        error,
        owns_source,
    )
}

pub(crate) fn record_source_failure(
    connection: &rusqlite::Connection,
    case_id: &domain::CaseId,
    source_id: &domain::DataSourceId,
    job_id: &domain::JobId,
    error: &CommandError,
    owns_source: bool,
) -> Result<(), CommandError> {
    let operation_id = super::source_import_operation_id(source_id, job_id);
    let operation = StorageControlRepo::new(connection)
        .find_operation(&operation_id)
        .map_err(CommandError::from_typed_service_error)?;
    let Some(operation) = operation else {
        return Ok(());
    };
    if operation.state == StorageOperationState::Published {
        return Ok(());
    }
    if !matches!(
        operation.state,
        StorageOperationState::Cancelled | StorageOperationState::Failed
    ) {
        let state = if error.category == "cancelled" {
            StorageOperationState::Cancelled
        } else {
            StorageOperationState::Failed
        };
        StorageControlRepo::new(connection)
            .update_operation_state(
                &operation_id,
                state,
                &Utc::now().to_rfc3339(),
                Some(&error.code),
            )
            .map_err(CommandError::from_typed_service_error)?;
    }
    if !owns_source {
        return Ok(());
    }
    super::failure_state::persist_failed_import(connection, source_id, error)?;
    let state = if error.category == "cancelled" {
        "cancelled"
    } else {
        "failed"
    };
    for capability in ["timeline", "artifacts"] {
        super::capability::mark_capability(
            connection,
            case_id,
            source_id,
            capability,
            state,
            Some(&error.message),
            Some(&error.code),
            None,
        )?;
    }
    Ok(())
}

pub(crate) fn open_factory(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
) -> Result<evidence_core::SharedReaderFactory, CommandError> {
    let factory = if source.kind == domain::DataSourceKind::NestedRange {
        evidence_access::source_runtime::nested_range::NestedRangeFactory::for_source(
            ctx.conn,
            ctx.case_root,
            ctx.case_id,
            &source.id,
        )
        .map(|factory| std::sync::Arc::new(factory) as evidence_core::SharedReaderFactory)
    } else if let Some(plan) = &ctx.import_config.collection_plan {
        plan.source_factory(
            &ctx.import_config.source_path,
            &ctx.import_config.kind,
            ctx.options.cancel_token,
        )
        .map_err(std::io::Error::other)
    } else {
        evidence_access::source_runtime::factory::open_factory_for_case(
            &ctx.import_config.source_path,
            &ctx.import_config.kind,
            ctx.options.cancel_token,
            &ctx.case_id.0,
        )
    }
    .map_err(super::resource_error::command_error)?;
    if source.kind == domain::DataSourceKind::NestedRange {
        factory
            .validate_snapshot()
            .map_err(super::resource_error::command_error)?;
    }
    Ok(factory)
}

pub(crate) fn bind_resume_view(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    factory: &dyn evidence_core::EvidenceReaderFactory,
    initialize_view: bool,
) -> Result<(), CommandError> {
    crate::resume::bind_source_view(
        ctx.source_connection()?,
        &source.id,
        factory,
        ctx.case_root,
        initialize_view,
    )
    .map_err(CommandError::from_typed_service_error)?;
    crate::resume::bind_collection_view(
        ctx.source_connection()?,
        ctx.import_config
            .collection_plan
            .as_ref()
            .map(|plan| plan.content_fingerprint())
            .as_deref(),
        initialize_view,
    )
    .map_err(CommandError::from_typed_service_error)
}

pub(super) fn finish_indexes(ctx: &ImportJobContext<'_>) -> Result<(), CommandError> {
    super::profile::measure_optional(
        ctx.profiler.as_ref(),
        domain::import::benchmark::ImportBenchmarkPhase::SourceIndexBuild,
        || {
            let source = persistence_source::detail::open_store(ctx.source_connection()?)
                .map_err(CommandError::from_typed_service_error)?
                .ok_or_else(|| CommandError::internal("source generation is missing"))?;
            source
                .database()
                .persist(persistence_source::fjall::PersistMode::SyncAll)
                .map_err(|error| CommandError::internal(error.to_string()))
        },
    )?;
    Ok(())
}
