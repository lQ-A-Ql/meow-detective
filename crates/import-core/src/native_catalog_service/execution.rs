use std::sync::atomic::Ordering;

use persistence_sqlite::repositories::job_repo::JobRepo;
use transport::CommandError;

use crate::import_pipeline::{
    context::{ImportContentKind, ImportJobContext},
    options::JobOutcomeCounts,
    setup, source_publication, source_revision, ImportJobOptions,
};

use super::{input, result, CatalogBuildResult, NativeCatalogError, NativeCatalogRequest};

pub fn build_native_catalog(
    request: NativeCatalogRequest<'_>,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    ensure_active(request.connection, request.case_root, request.cancel)?;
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
            max_import_workers: request.max_workers,
            max_analysis_workers: None,
            analysis_mode: crate::import_analysis::ImportAnalysisMode::MetadataOnly,
        },
        import_config: request.import_config,
        ds: Some(request.source),
        job_repo: JobRepo::new(request.connection),
        counts: &mut counts,
        content_kind: ImportContentKind::Filesystem,
        profiler: None,
        runtime: None,
    };
    let mut input = input::prepare(&ctx, request.source, &request.input_policy)?;
    let (source_connection, initialize) = setup::open_source(&ctx, request.source)?;
    ctx.source_conn = Some(&source_connection);
    input.bind(&mut ctx, request.source, initialize)?;
    let _workspace = setup::admit_workspace(&ctx)?;
    let catalog = {
        let lease = ctx
            .runtime
            .as_ref()
            .map(|runtime| runtime.publication_lease());
        let _fence = lease
            .as_ref()
            .map(|lease| lease.fence_connection(&source_connection));
        super::build_catalog(&mut ctx, request.source)?
    };
    input.validate(&ctx)?;
    source_revision::record_collection_verification(&ctx)?;
    let diagnostics = super::diagnostics::persist(&ctx, request.source, &catalog.stats)?;
    source_publication::publish_catalog_projection(
        &ctx,
        request.source,
        catalog.stats.total_size,
        &catalog.projection_digest,
        &input.acquisition,
        input.expected.as_ref().map(|capture| &capture.source),
        &|connection| {
            input::validate_registered_source(connection, ctx.case_id, request.source)
                .map_err(CommandError::from_service_error)?;
            input.validate_observation()
        },
    )?;
    result::published_result(
        &ctx,
        request.source,
        catalog,
        diagnostics,
        input.expected.as_ref(),
        &input.acquisition,
    )
}

fn ensure_active(
    connection: &rusqlite::Connection,
    case_root: &std::path::Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), NativeCatalogError> {
    if !connection.is_autocommit() {
        return Err(NativeCatalogError::ActiveCaseTransaction);
    }
    if cancel.load(Ordering::Acquire) {
        return Err(CommandError::cancelled("Catalog construction cancelled").into());
    }
    let path = connection
        .path()
        .ok_or(NativeCatalogError::SourceIdentity)?;
    if std::path::Path::new(path).canonicalize()? != case_root.join("app.db").canonicalize()? {
        return Err(NativeCatalogError::SourceIdentity);
    }
    Ok(())
}
