use std::time::{Duration, Instant};

use domain::import::{ImportPhase, ImportPhaseState};
use evidence_access::file_service::EnumerationStats;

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
        ImportPhase::Finalize,
        ImportPhaseState::Running,
        95,
        Duration::ZERO,
        "Finalizing...".into(),
        profile::phase_metrics(None, 0),
    )?;
    let started = Instant::now();
    let diagnostics = super::diagnostics::persist(ctx, source, stats)?;
    phases::checkpoint_source_database(ctx, source)?;
    profile::emit_timed_phase_profile(
        ctx,
        ImportPhase::Finalize,
        ImportPhaseState::Completed,
        95,
        started.elapsed(),
        "Catalog finalization complete".into(),
        profile::phase_metrics(None, 0),
    )?;
    ctx.check_active()?;
    Ok(diagnostics)
}
