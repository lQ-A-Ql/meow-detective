use persistence_source::store::PersistMode;
use persistence_source::SourceWriteSession;
use std::time::Instant;

use super::context::ImportJobContext;
use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;

mod cephfs;
mod generation;
mod projection_state;
use cephfs::mirror_namespace_locators;
use generation::{
    active_generation_root, publish as publish_source_generation, GenerationProgress,
    GenerationPublication,
};
use projection_state::{
    catalog_projection_is_published, ensure_projection_building, publish_projection_marker,
};

pub(crate) fn mirror_source_records(
    ctx: &mut ImportJobContext<'_>,
    source_id: &str,
) -> Result<String, CatalogBuildError> {
    ctx.check_generation_current()?;
    super::runtime::validate_current(ctx.conn, ctx.runtime.as_deref())?;
    let target = match ctx.content_kind {
        super::context::ImportContentKind::Filesystem => {
            persistence_source::control::ImportedSourceState::Ready
        }
        super::context::ImportContentKind::CephBlueStoreMetadata => {
            persistence_source::control::ImportedSourceState::ReadyMetadata
        }
    };
    persistence_source::control::record_import_target(ctx.source_connection()?, target)?;
    ctx.report_job_progress(96, "Projecting queryable records...")?;
    ctx.check_active()?;
    let layout = persistence_source::store::SourceBuildLayout::for_case_source(
        ctx.case_root,
        source_id,
        &ctx.job_id.0,
    )?;
    let (existing_generation, target_root) = active_generation_root(&layout);
    std::fs::create_dir_all(&target_root)?;
    let cancel = ctx.options.cancel_token;
    let deadline_unix_ms = ctx.options.deadline_unix_ms;
    let projection_start = Instant::now();
    let result = mirror_source_records_into_root(
        ctx.source_connection_mut()?,
        source_id,
        &target_root,
        cancel,
        deadline_unix_ms,
    );
    let projection_digest = result?;
    tracing::trace!(target:"meow_import_postprocess",stage="catalogProjectionRecords",
        elapsed_ns=projection_start.elapsed().as_nanos() as u64,existing_generation,"catalog records ready");
    ctx.check_generation_current()?;
    super::runtime::validate_current(ctx.conn, ctx.runtime.as_deref())?;
    let generation_start = Instant::now();
    publish_source_generation(
        GenerationPublication {
            layout: &layout,
            root: &target_root,
            existing: existing_generation,
            source_id,
            attempt: &ctx.job_id.0,
            digest: &projection_digest,
            cancel: ctx.options.cancel_token,
            deadline_unix_ms: ctx.options.deadline_unix_ms,
        },
        |progress| {
            let detail = match progress {
                GenerationProgress::Verifying { records, bytes } => {
                    format!("Verifying catalog generation: records={records} bytes={bytes}")
                }
                GenerationProgress::Verified => "Catalog generation verified".into(),
            };
            super::emit::emit_job_progress(ctx.event_sink(), &ctx.job_id.0, 96, &detail);
        },
    )?;
    tracing::trace!(target:"meow_import_postprocess",stage="catalogProjectionGeneration",
        elapsed_ns=generation_start.elapsed().as_nanos() as u64,"catalog generation published");
    ctx.check_active()?;
    persistence_source::control::bind_generation(ctx.source_connection()?, "source.fjall")?;
    ctx.report_job_progress(97, "Queryable record projection completed")?;
    Ok(projection_digest)
}

pub(crate) fn mirror_partition_data_for_import(
    ctx: &ImportJobContext<'_>,
    source_id: &str,
    partitions: &[evidence_access::datasource_service::PartitionRecord],
    gpt_disk_guid: Option<&str>,
) -> Result<(), CatalogBuildError> {
    let layout = persistence_source::store::SourceBuildLayout::for_case_source(
        ctx.case_root,
        source_id,
        &ctx.job_id.0,
    )?;
    let (_, target_root) = active_generation_root(&layout);
    std::fs::create_dir_all(&target_root)?;
    let source = persistence_source::runtime::open_source_read_write_at_path(&target_root)?;
    if target_root == layout.published_path() {
        ensure_projection_building(&source, source_id, "projection")?;
    }
    evidence_access::datasource_service::replace_partitions_from_probe(
        &source,
        &domain::DataSourceId(source_id.to_owned()),
        partitions,
        gpt_disk_guid,
    )?;
    source
        .persist(PersistMode::SyncAll)
        .map_err(CatalogBuildError::from)
}

fn mirror_source_records_into_root(
    source_connection: &mut SourceWriteSession,
    source_id: &str,
    source_root: &std::path::Path,
    cancel: &std::sync::atomic::AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<String, CatalogBuildError> {
    generation::check_active(cancel, deadline_unix_ms)?;
    let started = Instant::now();
    let digest = source_connection.with_deferred_tx(|transaction| {
    let source = persistence_source::runtime::open_source_read_write_at_path(source_root)?;
    let catalog_published = catalog_projection_is_published(&source, source_id)?;
    ensure_projection_building(&source, source_id, "projection")?;
    let copy_start=Instant::now();
    if !catalog_published {
        ::evidence_access::datasource_service::mirror_catalog_records_from_connection_with_control(
            &*transaction,
            &source,
            source_id,
            cancel,
            deadline_unix_ms,
        )?;
    }
    generation::check_active(cancel, deadline_unix_ms)?;
    tracing::trace!(target:"meow_import_postprocess",stage="catalogMirror",
        elapsed_ns=copy_start.elapsed().as_nanos() as u64,catalog_published,"catalog mirror completed");
    let metadata_start=Instant::now();
    mirror_namespace_locators(&*transaction, &source, source_id, cancel, deadline_unix_ms)?;
    generation::check_active(cancel, deadline_unix_ms)?;
    source.partition_projection_publish(source_id)?;
    generation::check_active(cancel, deadline_unix_ms)?;
    tracing::trace!(target:"meow_import_postprocess",stage="catalogMetadata",
        elapsed_ns=metadata_start.elapsed().as_nanos() as u64,"namespace and partition metadata published");
    let sync_start=Instant::now();
    source.persist(PersistMode::SyncAll)?;
    tracing::trace!(target:"meow_import_postprocess",stage="catalogSync",
        elapsed_ns=sync_start.elapsed().as_nanos() as u64,"catalog synchronized");
    let digest = publish_projection_marker(&source, source_id)?;
    generation::check_active(cancel, deadline_unix_ms)?;
        Ok::<_, CatalogBuildError>(digest)
    })?;
    tracing::info!(
        source_id,
        elapsed_ms = started.elapsed().as_millis(),
        "Fjall catalog projection committed"
    );
    Ok(digest)
}

pub(crate) fn mark_catalog_projection_seeded(
    source: &persistence_source::runtime::ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<(), evidence_access::datasource_service::CatalogProjectionError> {
    ::evidence_access::datasource_service::mark_catalog_projection_seeded(source, source_id)
}

pub fn begin_partition_projection(
    case_root: &std::path::Path,
    source_id: &domain::DataSourceId,
) -> Result<(), crate::native_catalog_service::NativeCatalogError> {
    let control = persistence_source::SourceWriteSession::open_existing_at_path(
        &persistence_source::control::source_db_path(case_root, source_id),
    )?;
    let root = persistence_source::control::bound_source_generation_root(&control, source_id)?;
    if !root.is_dir() {
        return Ok(());
    }
    let source = persistence_source::runtime::open_source_for_build(&control, source_id)?;
    ensure_projection_building(&source, &source_id.0, "projection")
}

#[cfg(test)]
#[path = "../../tests/unit/import_pipeline/fjall_projection.rs"]
mod tests;
