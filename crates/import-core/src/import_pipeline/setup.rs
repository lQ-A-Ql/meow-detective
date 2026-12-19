//! Set up source storage and resources without changing their ownership scope.
use super::{context::ImportJobContext, profile::measure_command};
use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
use chrono::Utc;
use domain::import::benchmark::ImportBenchmarkPhase as Phase;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationRecord;
use persistence_sqlite::repositories::StorageOperationState;

pub(crate) fn open_source(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
) -> Result<(persistence_source::SourceWriteSession, bool), CatalogBuildError> {
    let conn = measure_command(ctx.profiler.as_ref(), Phase::SourceDatabaseOpen, || {
        // Includes connection configuration, migrations and bulk-load recovery.
        persistence_source::SourceWriteSession::open_or_create(ctx.case_root, &source.id)
            .map_err(CatalogBuildError::from)
    })?;
    let operation_id =
        register_source_import_operation(ctx.conn, ctx.case_id, &source.id, ctx.job_id)?;
    StorageControlRepo::new(ctx.conn).update_operation_state(
        &operation_id,
        StorageOperationState::Running,
        &Utc::now().to_rfc3339(),
        None,
    )?;
    let layout = persistence_source::store::SourceBuildLayout::for_case_source(
        ctx.case_root,
        &source.id.0,
        &ctx.job_id.0,
    )?;
    if !layout.published_path().is_dir() {
        persistence_source::control::bind_generation(
            &conn,
            &format!("source.fjall.build.{}", ctx.job_id.0),
        )?;
    }
    super::begin_partition_projection(ctx.case_root, &source.id)?;
    let initialize = measure_command(
        ctx.profiler.as_ref(),
        Phase::SourceMetadataInitialize,
        || {
            persistence_source::repositories::DataSourceRepo::new(&conn)
                .upsert_source_local_metadata(ctx.case_id, source)?;
            let initialize = super::runtime::source_needs_initial_view(ctx.conn, &source.id)?;
            DataSourceRepo::new(ctx.conn).update_import_state(&source.id, "importing", None)?;
            Ok::<_, CatalogBuildError>(initialize)
        },
    )?;
    Ok((conn, initialize))
}

pub(crate) fn register_source_import_operation(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_id: &domain::CaseId,
    source_id: &domain::DataSourceId,
    job_id: &domain::JobId,
) -> Result<String, CatalogBuildError> {
    let operation_id = super::source_import_operation_id(source_id, job_id);
    let control = StorageControlRepo::new(connection);
    if let Some(operation) = control.find_operation(&operation_id)? {
        if operation.case_id != case_id.0
            || operation.source_id.as_deref() != Some(source_id.0.as_str())
            || operation.attempt_id != job_id.0
            || operation.operation_kind != "source_import"
        {
            return Err(CatalogBuildError::SourceOperationMismatch);
        }
        return Ok(operation_id);
    }
    let now = Utc::now().to_rfc3339();
    control.insert_operation(&StorageOperationRecord {
        operation_id: operation_id.clone(),
        case_id: case_id.0.clone(),
        source_id: Some(source_id.0.clone()),
        attempt_id: job_id.0.clone(),
        operation_kind: "source_import".into(),
        state: StorageOperationState::Planned,
        input_digest: None,
        expected_batch_digest: None,
        created_at: now.clone(),
        updated_at: now,
        last_error_code: None,
    })?;
    Ok(operation_id)
}

pub(crate) fn admit_workspace(
    ctx: &mut ImportJobContext<'_>,
) -> Result<Option<source_kernel::resources::Workspace>, CatalogBuildError> {
    if matches!(
        ctx.import_config.kind,
        domain::DataSourceKind::Raw | domain::DataSourceKind::E01
    ) {
        // RAW/E01 parsing reserves its real preparation peak then shrinks to
        // metadata in this same task owner. Enumeration retains its separate
        // conservative stage estimate; do not pin 1020 MiB until publication.
        measure_command(ctx.profiler.as_ref(), Phase::WorkspaceAdmission, || {
            ctx.check_active()
        })?;
        return Ok(None);
    }
    if !matches!(
        ctx.import_config.kind,
        domain::DataSourceKind::LocalDisk | domain::DataSourceKind::NestedRange
    ) {
        return Ok(None);
    }
    let admitted = measure_command(ctx.profiler.as_ref(), Phase::WorkspaceAdmission, || {
        ctx.resource_pool
            .workspace(ctx.options.cancel_token)
            .map_err(CatalogBuildError::from)
    })?;
    // Keep the conservative workspace floor, but capture its owner before any
    // factory metadata is parsed. Never rebind only future readers afterwards.
    ctx.resource_pool = admitted.pool();
    Ok(Some(admitted))
}
