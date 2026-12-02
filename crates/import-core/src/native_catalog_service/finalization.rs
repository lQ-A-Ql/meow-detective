use std::time::{Duration, Instant};

use evidence_access::file_service::EnumerationStats;
use transport::{
    dto::{ImportPhaseDto, ImportPhaseStateDto},
    CommandError,
};

use crate::import_pipeline::{context::ImportJobContext, phases, profile};

use super::{CatalogDiagnosticLocator, NativeCatalogError};

pub(super) fn prepare(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    stats: &EnumerationStats,
) -> Result<Option<CatalogDiagnosticLocator>, NativeCatalogError> {
    ctx.report_job_progress(95, "Finalizing...")?;
    profile::emit_timed_phase_profile(
        ctx,
        ImportPhaseDto::Finalize,
        ImportPhaseStateDto::Running,
        95,
        Duration::ZERO,
        "Finalizing...".into(),
    )?;
    let started = Instant::now();
    let diagnostics = super::diagnostics::persist(ctx, source, stats)?;
    phases::checkpoint_source_database(ctx, source)?;
    profile::emit_timed_phase_profile(
        ctx,
        ImportPhaseDto::Finalize,
        ImportPhaseStateDto::Completed,
        95,
        started.elapsed(),
        "Catalog finalization complete".into(),
    )?;
    if ctx.cancel_requested() {
        return Err(CommandError::cancelled("Catalog cancelled before publication").into());
    }
    Ok(diagnostics)
}
