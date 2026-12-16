use std::time::Instant;

use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::import::benchmark::{ImportBenchmarkPhase, ImportBenchmarkState};

use crate::import_pipeline::{
    context::ImportJobContext, profile::Counters, source_publication, source_revision,
};

use super::{
    build::BuiltCatalog, input, CatalogBuildResult, CatalogCounts, CatalogHandoff,
    CatalogPublicationGuard, NativeCatalogError,
};

pub(super) fn publish(
    ctx: &mut ImportJobContext<'_>,
    source: &domain::DataSource,
    catalog: BuiltCatalog,
    input: &input::PreparedInput,
    validate_publication: Option<&CatalogPublicationGuard<'_>>,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    let started = Instant::now();
    let outcome = complete(ctx, source, catalog, input, validate_publication);
    if let Some(profiler) = &ctx.profiler {
        let state = match &outcome {
            Ok(_) => ImportBenchmarkState::Completed,
            Err(error) if error.category() == ErrorCategory::Cancelled => {
                ImportBenchmarkState::Cancelled
            }
            Err(_) => ImportBenchmarkState::Failed,
        };
        profiler.record(
            None,
            ImportBenchmarkPhase::PostReady,
            Some(started.elapsed()),
            state,
            Counters::default(),
        );
        if outcome.is_ok() {
            profiler
                .check_output()
                .map_err(NativeCatalogError::from)
                .map_err(published_error)?;
        }
    }
    outcome
}

fn complete(
    ctx: &mut ImportJobContext<'_>,
    source: &domain::DataSource,
    catalog: BuiltCatalog,
    input: &input::PreparedInput,
    validate_publication: Option<&CatalogPublicationGuard<'_>>,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    ctx.check_active()?;
    input.validate(ctx)?;
    source_revision::record_collection_verification(ctx)?;
    let diagnostics = super::finalization::prepare(ctx, source, &catalog.stats)?;
    let handoff = CatalogHandoff {
        case_id: ctx.case_id.0.clone(),
        source_id: source.id.0.clone(),
        acquisition_id: input.acquisition.0.clone(),
        content: catalog.content,
        counts: CatalogCounts {
            files: catalog.stats.file_count,
            directories: catalog.stats.dir_count,
            total_bytes: catalog.stats.total_size,
            warnings: ctx.counts.warning_count,
            skipped: ctx.counts.skipped_count,
            failed: ctx.counts.failed_count,
            incomplete_diagnostics: catalog.stats.incomplete_catalog_diagnostic_count() as u64,
        },
        diagnostics: diagnostics.clone(),
        operation_id: crate::import_pipeline::source_import_operation_id(&source.id, ctx.job_id),
        attempt_id: ctx.job_id.0.clone(),
        batch_receipt: catalog.projection_digest.clone(),
    };
    let cancel = ctx.options.cancel_token;
    let deadline = ctx.options.deadline_unix_ms;
    let case_id = ctx.case_id;
    source_publication::publish_catalog_projection(
        ctx,
        source,
        input.expected.as_ref().map(|capture| &capture.source),
        &handoff,
        &|connection| {
            evidence_core::reader::check_read_control(cancel, deadline)?;
            if let Some(validate) = validate_publication {
                validate(connection)?;
            }
            input::validate_registered_source(connection, case_id, source)?;
            input.validate_observation()
        },
    )?;
    super::result::published_result(
        ctx,
        source,
        catalog,
        diagnostics,
        input.expected.as_ref(),
        &input.acquisition,
    )
    .map_err(published_error)
}

pub(super) fn published_error(error: NativeCatalogError) -> NativeCatalogError {
    NativeCatalogError::Published(Box::new(error))
}
