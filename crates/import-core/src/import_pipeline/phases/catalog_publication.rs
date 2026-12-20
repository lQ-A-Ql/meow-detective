//! Complete native catalog indexes and report enumeration progress.
use crate::import_pipeline::context::ImportJobContext;
use crate::import_pipeline::profile::emit_timed_phase_profile;
use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
use evidence_access::file_service;

pub(super) fn finish_catalog(
    ctx: &mut ImportJobContext<'_>,
    stats: &mut file_service::EnumerationStats,
) -> Result<(), CatalogBuildError> {
    let started = std::time::Instant::now();
    if let Some(plan) = &ctx.import_config.collection_plan {
        plan.validate_snapshot()?;
    }
    super::super::runtime::validate_current(ctx.conn, ctx.runtime.as_deref())?;
    super::super::runtime::finish_indexes(ctx)?;
    ctx.counts.add_warnings(stats.warnings.len());
    report_catalog_ready(ctx, stats, started.elapsed())?;
    Ok(())
}

fn report_catalog_ready(
    ctx: &ImportJobContext<'_>,
    stats: &file_service::EnumerationStats,
    elapsed: std::time::Duration,
) -> Result<(), CatalogBuildError> {
    let rows = stats.file_count + stats.dir_count;
    let warnings = stats.warnings.len();
    let rss_mb = source_kernel::resources::current_rss_mb();
    emit_timed_phase_profile(
        ctx,
        domain::import::ImportPhase::BuildIndexes,
        domain::import::ImportPhaseState::Completed,
        70,
        elapsed,
        format!(
            "File catalog indexes ready: phase=source-index rows={rows} files={} dirs={} warnings={warnings} rssMb={rss_mb}",
            stats.file_count, stats.dir_count,
        ),
        domain::import::ImportPhaseMetrics {
            rows_processed: rows,
            rows_total: Some(stats.file_count),
            warnings: u32::try_from(warnings).unwrap_or(u32::MAX),
            ..crate::import_pipeline::profile::phase_metrics(None, rss_mb)
        },
    )
}
