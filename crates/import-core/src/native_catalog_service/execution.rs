use persistence_sqlite::CaseReadAccess;

use crate::import_pipeline::{
    context::{ImportContentKind, ImportJobContext},
    options::JobOutcomeCounts,
    profile::measure_command,
    runtime, setup, ImportJobOptions,
};

use super::{
    input, CatalogBuildResult, CatalogPublicationGuard, NativeCatalogError, NativeCatalogRequest,
};

pub fn build_native_catalog(
    request: NativeCatalogRequest<'_>,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    let profiler = request.profiler;
    let outcome = execute(request);
    if let Some(profiler) = profiler {
        if outcome.is_ok() {
            profiler
                .check_output()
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
    let parent = source_kernel::resources::current_pool();
    // Admit allocations at their owners, not a whole-catalog byte floor.
    // The phase remains in benchmark output to measure creating the task scope.
    let owner = measure_command(
        request.profiler,
        domain::import::benchmark::ImportBenchmarkPhase::WorkspaceAdmission,
        || {
            parent
                .bounded_scope(parent.static_limits(), request.deadline_unix_ms)
                .map_err(NativeCatalogError::from)
        },
    )?;
    let resource_pool = owner.pool();
    let _resources = resource_pool.enter();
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
            event_sink: request.event_sink,
            cancel_token: request.cancel,
            deadline_unix_ms: request.deadline_unix_ms,
            max_import_workers: request.max_workers,
        },
        import_config: request.import_config,
        ds: Some(request.source),
        counts: &mut counts,
        content_kind: ImportContentKind::Filesystem,
        profiler: request.profiler.cloned(),
        runtime: None,
        generation_lease: None,
        initial_catalog: false,
        resource_pool,
    };
    ctx.report_job_progress(0, "Attaching data source")?;
    crate::import_pipeline::profile::emit_timed_phase_profile(
        &ctx,
        domain::import::ImportPhase::Attach,
        domain::import::ImportPhaseState::Running,
        0,
        std::time::Duration::ZERO,
        "Attaching data source".into(),
        crate::import_pipeline::profile::phase_metrics(None, 0),
    )?;
    let mut input = input::prepare(&ctx, request.source, &request.input_policy)?;
    let (mut source_connection, initialize) =
        match setup::open_source(&mut ctx, request.source, input.factory.as_deref()) {
            Ok(opened) => opened,
            Err(error) => return finish(&mut ctx, request.source, Err(error)),
        };
    ctx.source_conn = Some(&mut source_connection);
    let outcome = execute_catalog(
        &mut ctx,
        request.source,
        initialize,
        &mut input,
        request.validate_publication,
    );
    finish(&mut ctx, request.source, outcome)
}

fn execute_catalog(
    ctx: &mut ImportJobContext<'_>,
    source: &domain::DataSource,
    initialize: bool,
    input: &mut input::PreparedInput,
    validate_publication: Option<&CatalogPublicationGuard<'_>>,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    input.bind(ctx, source, initialize)?;
    ctx.generation_lease = Some(domain::structure::RevisionReadLease::acquire_generation(
        &ctx.case_id.0,
        &source.id.0,
    ));
    let catalog = build_fenced(ctx, source)?;
    let result = super::completion::publish(ctx, source, catalog, input, validate_publication)?;
    crate::import_pipeline::phases::emit_data_source_ready(ctx, source)
        .map_err(super::completion::published_error)?;
    Ok(result)
}

fn build_fenced(
    ctx: &mut ImportJobContext<'_>,
    source: &domain::DataSource,
) -> Result<super::build::BuiltCatalog, NativeCatalogError> {
    let lease = ctx
        .runtime
        .as_ref()
        .map(|runtime| runtime.publication_lease());
    let source_session = ctx
        .source_conn
        .take()
        .ok_or(NativeCatalogError::SourceConnectionMissing)?;
    let mut build = |session: &mut persistence_source::SourceWriteSession| {
        let mut child = ImportJobContext {
            conn: &mut *ctx.conn,
            source_conn: Some(session),
            case_id: ctx.case_id,
            case_root: ctx.case_root,
            source_path: ctx.source_path,
            job_id: ctx.job_id,
            options: ctx.options,
            import_config: ctx.import_config.clone(),
            ds: ctx.ds,
            counts: &mut *ctx.counts,
            content_kind: ctx.content_kind,
            profiler: ctx.profiler.clone(),
            runtime: ctx.runtime.clone(),
            generation_lease: ctx.generation_lease.take(),
            initial_catalog: ctx.initial_catalog,
            resource_pool: ctx.resource_pool.clone(),
        };
        let outcome = super::build_catalog(&mut child, source);
        ctx.import_config = child.import_config;
        ctx.content_kind = child.content_kind;
        ctx.runtime = child.runtime;
        ctx.generation_lease = child.generation_lease;
        outcome
    };
    let outcome = match lease {
        Some(lease) => lease.with_source_fence(source_session, build),
        None => build(source_session),
    };
    ctx.source_conn = Some(source_session);
    outcome
}

fn finish(
    ctx: &mut ImportJobContext<'_>,
    source: &domain::DataSource,
    outcome: Result<CatalogBuildResult, NativeCatalogError>,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    if let Err(error) = &outcome {
        if !matches!(error, NativeCatalogError::Published(_))
            && matches!(
                source_kernel::resources::ResourceError::find(error),
                Some(source_kernel::resources::ResourceError::Busy)
            )
        {
            return outcome;
        }
        runtime::record_failure(ctx, source, error)?;
    }
    outcome
}

fn ensure_active(
    connection: &persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    cancel: &std::sync::atomic::AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), NativeCatalogError> {
    if !connection.is_autocommit() {
        return Err(NativeCatalogError::ActiveCaseTransaction);
    }
    evidence_core::reader::check_read_control(cancel, deadline_unix_ms)?;
    let path = connection
        .database_path()
        .ok_or(NativeCatalogError::SourceIdentity)?;
    if path.canonicalize()? != case_root.join("app.db").canonicalize()? {
        return Err(NativeCatalogError::SourceIdentity);
    }
    Ok(())
}
