use std::time::Instant;
use transport::dto::{ImportPhaseDto, ImportPhaseStateDto};
use transport::CommandError;

use crate::import_pipeline::context::ImportJobContext;
use crate::import_pipeline::profile::elapsed_ms;
use evidence_access::file_service;
use source_kernel::source_db;

pub(crate) fn emit_data_source_ready(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
) -> Result<(), CommandError> {
    super::super::runtime::validate_current(ctx.conn, ctx.runtime.as_deref())?;
    let summary = file_service::get_data_sources_for_case(ctx.conn, ctx.case_root, ctx.case_id)
        .map_err(CommandError::from_service_error)?
        .into_iter()
        .find(|item| item.id == source.id.0)
        .ok_or_else(|| CommandError::internal("published source summary is missing"))?;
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
) -> Result<(), CommandError> {
    let connection = ctx.source_connection()?;
    let started = Instant::now();
    super::super::profile::measure_optional(
        ctx.profiler.as_ref(),
        transport::dto::import_benchmark::ImportBenchmarkPhaseDto::Checkpoint,
        || source_db::checkpoint_source_db(connection),
    )
    .map_err(|error| {
        tracing::error!(data_source_id = %source.id.0, %error, "Source checkpoint failed");
        CommandError::from_service_error(error)
    })?;
    super::super::profile::emit_timed_phase_profile(
        ctx,
        ImportPhaseDto::Checkpoint,
        ImportPhaseStateDto::Completed,
        95,
        started.elapsed(),
        format!(
            "Source checkpoint complete: phase=checkpoint elapsedMs={} rssMb={}",
            elapsed_ms(started.elapsed()),
            source_kernel::runtime_resources::current_rss_mb()
        ),
    )
}
