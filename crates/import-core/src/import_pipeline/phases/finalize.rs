use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
use domain::import::{ImportPhase, ImportPhaseState};
use std::time::Instant;

use crate::import_pipeline::context::ImportJobContext;
use crate::import_pipeline::profile::elapsed_ms;
use evidence_access::file_service;
use persistence_source::control as source_db;

pub(crate) fn emit_data_source_ready(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
) -> Result<(), CatalogBuildError> {
    super::super::runtime::validate_current(ctx.conn, ctx.runtime.as_deref())?;
    let summary =
        file_service::get_data_source_for_case(ctx.conn, ctx.case_root, ctx.case_id, &source.id)?;
    super::super::runtime::validate_current(ctx.conn, ctx.runtime.as_deref())?;
    super::super::emit::emit_data_source_imported(
        ctx.event_sink(),
        &ctx.case_id.0,
        &summary,
        &ctx.job_id.0,
    );
    Ok(())
}

pub(crate) fn checkpoint_source_database(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
) -> Result<(), CatalogBuildError> {
    let connection = ctx.source_connection()?;
    let started = Instant::now();
    super::super::profile::measure_optional(
        ctx.profiler.as_ref(),
        domain::import::benchmark::ImportBenchmarkPhase::Checkpoint,
        || source_db::checkpoint_source_db(connection),
    )
    .map_err(|error| {
        tracing::error!(data_source_id = %source.id.0, %error, "Source checkpoint failed");
        CatalogBuildError::from(error)
    })?;
    let elapsed = started.elapsed();
    let rss_mb = source_kernel::resources::current_rss_mb();
    super::super::profile::emit_timed_phase_profile(
        ctx,
        ImportPhase::Checkpoint,
        ImportPhaseState::Completed,
        95,
        elapsed,
        format!(
            "Source checkpoint complete: phase=checkpoint elapsedMs={} rssMb={rss_mb}",
            elapsed_ms(elapsed),
        ),
        super::super::profile::phase_metrics(None, rss_mb),
    )
}
