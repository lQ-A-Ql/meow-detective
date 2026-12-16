use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
use domain::import::benchmark::ImportBenchmarkPhase as Phase;
use evidence_access::file_service::EnumerationStats;

use crate::import_pipeline::{context::ImportJobContext, fjall_projection, phases, profile};

use super::CatalogContent;

pub(crate) struct BuiltCatalog {
    pub stats: EnumerationStats,
    pub content: CatalogContent,
    pub projection_digest: String,
}

/// Builds the catalog through shared native enumeration and projection components.
pub(crate) fn build_catalog(
    ctx: &mut ImportJobContext<'_>,
    source: &domain::DataSource,
) -> Result<BuiltCatalog, CatalogBuildError> {
    let _resource_scope = ctx
        .runtime
        .as_ref()
        .map(|runtime| runtime.publication_lease().resource_pool().enter());
    let profiler = ctx.profiler.clone();
    let stats = profile::measure_command(profiler.as_ref(), Phase::Catalog, || {
        phases::enumerate::run_enumeration_phase(ctx, source)
    })?;
    let content = catalog_content(ctx)?;
    let projection_digest =
        profile::measure_command(profiler.as_ref(), Phase::CatalogProjection, || {
            fjall_projection::mirror_source_records(ctx, &source.id.0)
        })?;
    Ok(BuiltCatalog {
        stats,
        content,
        projection_digest,
    })
}

fn catalog_content(ctx: &ImportJobContext<'_>) -> Result<CatalogContent, CatalogBuildError> {
    if ctx.content_kind == crate::import_pipeline::context::ImportContentKind::CephBlueStoreMetadata
    {
        return Ok(CatalogContent::BlueStoreInventory);
    }
    if let Some(plan) = &ctx.import_config.collection_plan {
        let member = ctx
            .import_config
            .import_set
            .as_ref()
            .ok_or(CatalogBuildError::CollectionMemberMissing)?;
        let probe = plan.member_probe(
            member.member_index as usize,
            &ctx.import_config.source_path,
            &ctx.import_config.kind,
        )?;
        if probe.candidates.is_empty() && probe.unsupported_volumes.is_empty() {
            return Ok(CatalogContent::StorageMember);
        }
    }
    Ok(CatalogContent::Filesystem)
}
