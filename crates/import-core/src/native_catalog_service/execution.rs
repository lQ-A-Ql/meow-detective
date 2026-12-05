use persistence_sqlite::repositories::job_repo::JobRepo;
use transport::CommandError;

use crate::import_pipeline::{
    context::{ImportContentKind, ImportJobContext},
    options::JobOutcomeCounts,
    runtime, setup, ImportJobOptions,
};

use super::{
    input, CatalogBuildResult, CatalogPublicationGuard, NativeCatalogError, NativeCatalogRequest,
};

pub fn build_native_catalog(
    request: NativeCatalogRequest<'_>,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    let profiler = request.profiler;
    let process =
        profiler.map(|_| source_kernel::runtime_resources::ProcessCounterSnapshot::capture());
    let started = std::time::Instant::now();
    let outcome = execute(request);
    if let (Some(profiler), Some(process)) = (profiler, process) {
        profiler.record_process_usage(process.usage_until(
            source_kernel::runtime_resources::ProcessCounterSnapshot::capture(),
            started.elapsed(),
        ));
        if outcome.is_ok() {
            profiler
                .check_output()
                .map_err(CommandError::from_typed_service_error)
                .map_err(NativeCatalogError::from)
                .map_err(super::completion::published_error)?;
        }
    }
    outcome
}

fn execute(request: NativeCatalogRequest<'_>) -> Result<CatalogBuildResult, NativeCatalogError> {
    ensure_active(
        request.connection,
        request.case_root,
        request.cancel,
        request.deadline_unix_ms,
    )?;
    let mut counts = JobOutcomeCounts::default();
    let source_path = request.import_config.source_path_display.clone();
    let mut ctx = ImportJobContext {
        conn: request.connection,
        source_conn: None,
        case_id: request.case_id,
        case_root: request.case_root,
        source_path: &source_path,
        job_id: request.job_id,
        options: ImportJobOptions {
            projection_policy: timeline::TimelineProjectionPolicy::default(),
            event_sink: request.event_sink,
            cancel_token: request.cancel,
            deadline_unix_ms: request.deadline_unix_ms,
            max_import_workers: request.max_workers,
            max_analysis_workers: None,
            analysis_mode: crate::import_analysis::ImportAnalysisMode::MetadataOnly,
        },
        import_config: request.import_config,
        ds: Some(request.source),
        job_repo: JobRepo::new(request.connection),
        counts: &mut counts,
        content_kind: ImportContentKind::Filesystem,
        profiler: request.profiler.cloned(),
        runtime: None,
        generation_lease: None,
    };
    ctx.report_job_progress(0, "Attaching data source")?;
    crate::import_pipeline::profile::emit_timed_phase_profile(
        &ctx,
        transport::dto::ImportPhaseDto::Attach,
        transport::dto::ImportPhaseStateDto::Running,
        0,
        std::time::Duration::ZERO,
        "Attaching data source".into(),
    )?;
    let mut input = input::prepare(&ctx, request.source, &request.input_policy)?;
    let (source_connection, initialize) = match setup::open_source(&ctx, request.source) {
        Ok(opened) => opened,
        Err(error) => return finish(&ctx, request.source, Err(error.into())),
    };
    ctx.source_conn = Some(&source_connection);
    let outcome = execute_catalog(
        &mut ctx,
        request.source,
        &source_connection,
        initialize,
        &mut input,
        request.validate_publication,
    );
    finish(&ctx, request.source, outcome)
}

fn execute_catalog(
    ctx: &mut ImportJobContext<'_>,
    source: &domain::DataSource,
    source_connection: &rusqlite::Connection,
    initialize: bool,
    input: &mut input::PreparedInput,
    validate_publication: Option<&CatalogPublicationGuard<'_>>,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    input.bind(ctx, source, initialize)?;
    ctx.generation_lease = Some(domain::structure::RevisionReadLease::acquire_generation(
        &ctx.case_id.0,
        &source.id.0,
    ));
    let _workspace = setup::admit_workspace(ctx)?;
    let catalog = {
        let lease = ctx
            .runtime
            .as_ref()
            .map(|runtime| runtime.publication_lease());
        let _fence = lease
            .as_ref()
            .map(|lease| lease.fence_connection(source_connection));
        super::build_catalog(ctx, source)?
    };
    let result = super::completion::publish(ctx, source, catalog, input, validate_publication)?;
    crate::import_pipeline::phases::emit_data_source_ready(ctx, source)
        .map_err(NativeCatalogError::from)
        .map_err(super::completion::published_error)?;
    Ok(result)
}

fn finish(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    outcome: Result<CatalogBuildResult, NativeCatalogError>,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    if let Err(error) = &outcome {
        if matches!(error, NativeCatalogError::Operation(command) if command.code == "RESOURCE_BUSY")
        {
            return outcome;
        }
        let command = match error {
            NativeCatalogError::Operation(command) => command.clone(),
            error => CommandError::from_service_error(error),
        };
        runtime::record_failure(ctx, source, &command)?;
    }
    outcome
}

fn ensure_active(
    connection: &rusqlite::Connection,
    case_root: &std::path::Path,
    cancel: &std::sync::atomic::AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), NativeCatalogError> {
    if !connection.is_autocommit() {
        return Err(NativeCatalogError::ActiveCaseTransaction);
    }
    evidence_core::reader::check_read_control(cancel, deadline_unix_ms)
        .map_err(crate::import_pipeline::resource_error::command_error)?;
    let path = connection
        .path()
        .ok_or(NativeCatalogError::SourceIdentity)?;
    if std::path::Path::new(path).canonicalize()? != case_root.join("app.db").canonicalize()? {
        return Err(NativeCatalogError::SourceIdentity);
    }
    Ok(())
}
