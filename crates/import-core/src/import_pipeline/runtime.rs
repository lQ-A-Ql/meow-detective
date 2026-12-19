use super::context::ImportJobContext;
use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
use chrono::Utc;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationState;

pub(super) fn source_needs_initial_view(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &domain::DataSourceId,
) -> Result<bool, CatalogBuildError> {
    Ok(persistence_sqlite::repositories::DataSourceRepo::new(conn)
        .find_storage(source)?
        .is_some_and(|storage| matches!(storage.import_state.as_str(), "pending" | "frozen")))
}

pub(crate) fn validate_current(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    runtime: Option<&evidence_access::source_runtime::SourceRuntime>,
) -> Result<(), CatalogBuildError> {
    if let Some(runtime) = runtime {
        super::source_revision::require_current(conn, runtime.identity())?;
        runtime.publication_lease().validate()?;
    }
    Ok(())
}

pub(crate) fn record_failure(
    ctx: &mut ImportJobContext<'_>,
    ds: &domain::DataSource,
    error: &CatalogBuildError,
) -> Result<(), CatalogBuildError> {
    let lease = ctx.runtime.as_ref().map(|r| r.publication_lease());
    let owns_source = lease
        .as_ref()
        .is_none_or(|lease| lease.owns_failure_state());
    let record = |connection: &mut persistence_sqlite::CaseWriteSession| {
        record_source_failure(
            connection,
            ctx.case_id,
            &ds.id,
            ctx.job_id,
            error,
            owns_source,
        )
    };
    match lease.as_ref().filter(|_| owns_source) {
        Some(lease) => lease.with_case_failure_fence(ctx.conn, record),
        None => record(ctx.conn),
    }
}

pub(crate) fn record_source_failure(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_id: &domain::CaseId,
    source_id: &domain::DataSourceId,
    job_id: &domain::JobId,
    error: &CatalogBuildError,
    owns_source: bool,
) -> Result<(), CatalogBuildError> {
    let operation_id = super::source_import_operation_id(source_id, job_id);
    let operation = StorageControlRepo::new(connection).find_operation(&operation_id)?;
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
        let state = if error.category() == ErrorCategory::Cancelled {
            StorageOperationState::Cancelled
        } else {
            StorageOperationState::Failed
        };
        StorageControlRepo::new(connection).update_operation_state(
            &operation_id,
            state,
            &Utc::now().to_rfc3339(),
            Some(error.persistence_code()),
        )?;
    }
    if !owns_source {
        return Ok(());
    }
    super::failure_state::persist_failed_import(connection, source_id, error)?;
    let state = if error.category() == ErrorCategory::Cancelled {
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
            Some(error),
            None,
        )?;
    }
    Ok(())
}

pub(crate) fn open_factory(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
) -> Result<evidence_core::SharedReaderFactory, CatalogBuildError> {
    let factory = if source.kind == domain::DataSourceKind::NestedRange {
        evidence_access::source_runtime::NestedRangeFactory::for_source(
            ctx.conn,
            ctx.case_root,
            ctx.case_id,
            &source.id,
        )
        .map(|factory| std::sync::Arc::new(factory) as evidence_core::SharedReaderFactory)?
    } else if let Some(plan) = &ctx.import_config.collection_plan {
        plan.source_factory(
            &ctx.import_config.source_path,
            &ctx.import_config.kind,
            ctx.options.cancel_token,
        )?
    } else {
        evidence_access::source_runtime::open_factory_in_pool(
            &ctx.import_config.source_path,
            &ctx.import_config.kind,
            ctx.options.cancel_token,
            Some(&ctx.case_id.0),
            ctx.resource_pool.clone(),
        )?
    };
    if source.kind == domain::DataSourceKind::NestedRange {
        factory.validate_snapshot()?;
    }
    Ok(factory)
}

pub(crate) fn bind_resume_view(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    factory: &dyn evidence_core::EvidenceReaderFactory,
    initialize_view: bool,
) -> Result<(), CatalogBuildError> {
    crate::resume::bind_source_view(
        ctx.source_connection()?,
        &source.id,
        factory,
        ctx.case_root,
        initialize_view,
    )
    .map_err(CatalogBuildError::from)?;
    crate::resume::bind_collection_view(
        ctx.source_connection()?,
        ctx.import_config
            .collection_plan
            .as_ref()
            .map(|plan| plan.content_fingerprint())
            .as_deref(),
        initialize_view,
    )
    .map_err(CatalogBuildError::from)
}

pub(super) fn finish_indexes(ctx: &ImportJobContext<'_>) -> Result<(), CatalogBuildError> {
    super::profile::measure_optional(
        ctx.profiler.as_ref(),
        domain::import::benchmark::ImportBenchmarkPhase::SourceIndexBuild,
        || {
            let source =
                persistence_source::runtime::open_store_for_write(ctx.source_connection()?)?
                    .ok_or(CatalogBuildError::GenerationMissing)?;
            source
                .database()
                .persist(persistence_source::store::PersistMode::SyncAll)
                .map_err(CatalogBuildError::from)
        },
    )?;
    Ok(())
}
