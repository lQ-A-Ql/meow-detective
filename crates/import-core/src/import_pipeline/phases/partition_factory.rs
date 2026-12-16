use crate::import_pipeline::context::ImportJobContext;
use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
use evidence_access::datasource_service;

pub(super) fn partition_factory(
    ctx: &ImportJobContext<'_>,
    candidates: &[datasource_service::ImageFilesystemCandidate],
    index: usize,
) -> Result<Option<evidence_core::SharedReaderFactory>, CatalogBuildError> {
    let indices = datasource_service::assign_effective_partition_indices(candidates);
    let candidate = candidates
        .iter()
        .enumerate()
        .find(|(position, candidate)| {
            datasource_service::effective_partition_index(candidate, *position, &indices) == index
        })
        .map(|(_, candidate)| candidate);
    if let Some(candidate) = candidate.filter(|candidate| candidate.lvm_identity.is_some()) {
        let Some(plan) = &ctx.import_config.collection_plan else {
            return ctx
                .runtime
                .as_ref()
                .map(|runtime| {
                    crate::native_catalog_service::SourceLocalLvmFactory::new(
                        &ctx.import_config.source_path,
                        runtime.factory(ctx.options.cancel_token, ctx.options.deadline_unix_ms),
                        candidate,
                    )
                    .map(|factory| {
                        std::sync::Arc::new(factory) as evidence_core::SharedReaderFactory
                    })
                    .map_err(CatalogBuildError::from)
                })
                .transpose();
        };
        let factory = plan.logical_volume_factory(candidate)?;
        if let Some(scope) = ctx.runtime.as_ref().and_then(|runtime| {
            runtime
                .factory(ctx.options.cancel_token, ctx.options.deadline_unix_ms)
                .reader_scope()
        }) {
            factory.bind_reader_scope(scope);
        }
        let runtime = ctx
            .runtime
            .as_ref()
            .ok_or(CatalogBuildError::SourceRuntimeMissing)?;
        return Ok(Some(runtime.factory_for(
            factory,
            ctx.options.cancel_token,
            ctx.options.deadline_unix_ms,
        )));
    }
    Ok(ctx
        .runtime
        .as_ref()
        .map(|runtime| runtime.factory(ctx.options.cancel_token, ctx.options.deadline_unix_ms)))
}
