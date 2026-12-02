//! Complete native catalog indexes and report enumeration progress.
use crate::import_pipeline::context::ImportJobContext;
use crate::import_pipeline::profile::emit_timed_phase_profile;
use evidence_access::file_service;
use transport::CommandError;

pub(super) fn finish_catalog(
    ctx: &mut ImportJobContext<'_>,
    stats: &mut file_service::EnumerationStats,
) -> Result<(), CommandError> {
    let started = std::time::Instant::now();
    if let Some(plan) = &ctx.import_config.collection_plan {
        plan.validate_snapshot()
            .map_err(CommandError::from_typed_service_error)?;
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
) -> Result<(), CommandError> {
    emit_timed_phase_profile(
        ctx,
        transport::dto::ImportPhaseDto::BuildIndexes,
        transport::dto::ImportPhaseStateDto::Completed,
        70,
        elapsed,
        format!(
            "File catalog indexes ready: phase=source-index rows={} files={} dirs={} warnings={} rssMb={}",
            stats.file_count + stats.dir_count,
            stats.file_count,
            stats.dir_count,
            stats.warnings.len(),
            source_kernel::runtime_resources::current_rss_mb()
        ),
    )
}
