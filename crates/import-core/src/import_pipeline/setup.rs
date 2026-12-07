//! Set up source storage and resources without changing their ownership scope.
use super::{context::ImportJobContext, profile::measure_command};
use chrono::Utc;
use domain::import::benchmark::ImportBenchmarkPhase as Phase;
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    storage_control_repo::{StorageControlRepo, StorageOperationRecord, StorageOperationState},
};
use source_kernel::connection::command_error_from_db;
use transport::CommandError;

pub(crate) fn open_source(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
) -> Result<(rusqlite::Connection, bool), CommandError> {
    let conn = measure_command(ctx.profiler.as_ref(), Phase::SourceDatabaseOpen, || {
        // Includes connection configuration, migrations and bulk-load recovery.
        source_kernel::source_db::open_source_db(ctx.case_root, &source.id)
            .map_err(CommandError::from_service_error)
    })?;
    let operation_id =
        register_source_import_operation(ctx.conn, ctx.case_id, &source.id, ctx.job_id)?;
    StorageControlRepo::new(ctx.conn)
        .update_operation_state(
            &operation_id,
            StorageOperationState::Running,
            &Utc::now().to_rfc3339(),
            None,
        )
        .map_err(command_error_from_db)?;
    let layout = persistence_source::fjall::SourceBuildLayout::for_case_source(
        ctx.case_root,
        &source.id.0,
        &ctx.job_id.0,
    )
    .map_err(|error| CommandError::internal(error.to_string()))?;
    if !layout.published_path().is_dir() {
        persistence_source::detail::bind_generation(
            &conn,
            &format!("source.fjall.build.{}", ctx.job_id.0),
        )
        .map_err(CommandError::from_service_error)?;
    }
    super::begin_partition_projection(ctx.case_root, &source.id)?;
    let initialize = measure_command(
        ctx.profiler.as_ref(),
        Phase::SourceMetadataInitialize,
        || {
            DataSourceRepo::new(&conn)
                .upsert_source_local_metadata(ctx.case_id, source)
                .map_err(CommandError::from_service_error)?;
            let initialize = super::runtime::source_needs_initial_view(ctx.conn, &source.id)?;
            DataSourceRepo::new(ctx.conn)
                .update_import_state(&source.id, "importing", None)
                .map_err(CommandError::from_service_error)?;
            Ok::<_, CommandError>(initialize)
        },
    )?;
    Ok((conn, initialize))
}

pub(crate) fn register_source_import_operation(
    connection: &rusqlite::Connection,
    case_id: &domain::CaseId,
    source_id: &domain::DataSourceId,
    job_id: &domain::JobId,
) -> Result<String, CommandError> {
    let operation_id = super::source_import_operation_id(source_id, job_id);
    let control = StorageControlRepo::new(connection);
    if let Some(operation) = control
        .find_operation(&operation_id)
        .map_err(command_error_from_db)?
    {
        if operation.case_id != case_id.0
            || operation.source_id.as_deref() != Some(source_id.0.as_str())
            || operation.attempt_id != job_id.0
            || operation.operation_kind != "source_import"
        {
            return Err(CommandError::conflict(
                "Source import operation identity differs",
            ));
        }
        return Ok(operation_id);
    }
    let now = Utc::now().to_rfc3339();
    control
        .insert_operation(&StorageOperationRecord {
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
        })
        .map_err(command_error_from_db)?;
    Ok(operation_id)
}

pub(crate) fn admit_workspace(
    ctx: &ImportJobContext<'_>,
) -> Result<Option<source_kernel::resource_budget::Workspace>, CommandError> {
    let Some(runtime) = &ctx.runtime else {
        return Ok(None);
    };
    let admitted = measure_command(ctx.profiler.as_ref(), Phase::WorkspaceAdmission, || {
        source_kernel::resource_budget::global_pool()
            .workspace(ctx.options.cancel_token)
            .map_err(CommandError::from_typed_service_error)
    })?;
    runtime.publication_lease().bind_pool(admitted.pool());
    Ok(Some(admitted))
}
