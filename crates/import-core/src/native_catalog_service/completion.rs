use std::time::Instant;

use transport::{
    dto::import_benchmark::{ImportBenchmarkPhaseDto, ImportBenchmarkStateDto},
    CommandError,
};

use crate::import_pipeline::{
    context::ImportJobContext, profile::Counters, source_publication, source_revision,
};

use super::{
    build::BuiltCatalog, input, CatalogBuildResult, CatalogCounts, CatalogHandoff,
    CatalogPublicationGuard, NativeCatalogError,
};

pub(super) fn publish(
    ctx: &ImportJobContext<'_>,
    source: &domain::DataSource,
    catalog: BuiltCatalog,
    input: &input::PreparedInput,
    validate_publication: Option<&CatalogPublicationGuard<'_>>,
) -> Result<CatalogBuildResult, NativeCatalogError> {
    let started = Instant::now();
    let outcome = complete(ctx, source, catalog, input, validate_publication);
    if let Some(profiler) = &ctx.profiler {
        let state = match &outcome {
            Ok(_) => ImportBenchmarkStateDto::Completed,
            Err(NativeCatalogError::Operation(error)) if error.category == "cancelled" => {
                ImportBenchmarkStateDto::Cancelled
            }
            Err(_) => ImportBenchmarkStateDto::Failed,
        };
        profiler.record(
            None,
            ImportBenchmarkPhaseDto::PostReady,
            Some(started.elapsed()),
            state,
            Counters::default(),
        );
        if outcome.is_ok() {
            profiler
                .check_output()
                .map_err(CommandError::from_typed_service_error)
                .map_err(NativeCatalogError::from)
                .map_err(published_error)?;
        }
    }
    outcome
}

fn complete(
    ctx: &ImportJobContext<'_>,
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
    let handoff_json =
        serde_json::to_string(&handoff).map_err(NativeCatalogError::ResultEncoding)?;
    source_publication::publish_catalog_projection(
        ctx,
        source,
        catalog.stats.total_size,
        &catalog.projection_digest,
        &input.acquisition,
        input.expected.as_ref().map(|capture| &capture.source),
        &handoff,
        &handoff_json,
        &infrastructure::hashing::sha256_bytes(handoff_json.as_bytes()),
        &|connection| {
            ctx.check_active()?;
            if let Some(validate) = validate_publication {
                validate(connection)?;
            }
            input::validate_registered_source(connection, ctx.case_id, source)
                .map_err(CommandError::from_service_error)?;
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
    if matches!(&error, NativeCatalogError::Operation(command) if command.code == "RESOURCE_BUSY")
        || matches!(
            source_kernel::resource_budget::ResourceError::find(&error),
            Some(source_kernel::resource_budget::ResourceError::Busy)
        )
    {
        return CommandError::io(error.to_string()).into();
    }
    error
}
