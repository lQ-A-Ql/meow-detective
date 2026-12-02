use persistence_source::fjall::PersistMode;
use rusqlite::Connection;
use std::time::Instant;

use super::context::ImportJobContext;
use transport::CommandError;

mod cephfs;
mod generation;
mod projection_state;
mod projections;
use cephfs::mirror_namespace_locators;
use generation::{
    active_generation_root, publish as publish_source_generation, GenerationProgress,
    GenerationPublication,
};
use projection_state::{
    catalog_projection_is_published, ensure_projection_building, publish_projection_marker,
};

pub(crate) fn mirror_source_records(
    ctx: &ImportJobContext<'_>,
    source_id: &str,
) -> Result<String, CommandError> {
    let target = match ctx.content_kind {
        super::context::ImportContentKind::Filesystem => {
            persistence_source::control::import_state::ImportedSourceState::Ready
        }
        super::context::ImportContentKind::CephBlueStoreMetadata => {
            persistence_source::control::import_state::ImportedSourceState::ReadyMetadata
        }
    };
    persistence_source::control::import_state::record_import_target(
        ctx.source_connection()?,
        target,
    )
    .map_err(CommandError::from_service_error)?;
    ctx.report_job_progress(96, "Projecting queryable records...")?;
    generation::check_cancel(ctx.options.cancel_token)?;
    let layout = persistence_source::fjall::SourceBuildLayout::for_case_source(
        ctx.case_root,
        source_id,
        &ctx.job_id.0,
    )
    .map_err(|error| CommandError::internal(error.to_string()))?;
    let (existing_generation, target_root) = active_generation_root(&layout);
    std::fs::create_dir_all(&target_root)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let result = mirror_source_records_into_root(
        ctx.source_connection()?,
        source_id,
        &target_root,
        ctx.options.cancel_token,
    );
    let projection_digest = result?;
    publish_source_generation(
        GenerationPublication {
            layout: &layout,
            root: &target_root,
            existing: existing_generation,
            source_id,
            attempt: &ctx.job_id.0,
            digest: &projection_digest,
            cancel: ctx.options.cancel_token,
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
    generation::check_cancel(ctx.options.cancel_token)?;
    persistence_source::detail::bind_generation(ctx.source_connection()?, "source.fjall")
        .map_err(CommandError::from_service_error)?;
    ctx.report_job_progress(97, "Queryable record projection completed")?;
    Ok(projection_digest)
}

pub(crate) fn mirror_partition_data_for_import(
    ctx: &ImportJobContext<'_>,
    source_id: &str,
    partitions: &[evidence_access::datasource_service::PartitionRecord],
    gpt_disk_guid: Option<&str>,
) -> Result<(), CommandError> {
    let layout = persistence_source::fjall::SourceBuildLayout::for_case_source(
        ctx.case_root,
        source_id,
        &ctx.job_id.0,
    )
    .map_err(|error| CommandError::internal(error.to_string()))?;
    let (_, target_root) = active_generation_root(&layout);
    std::fs::create_dir_all(&target_root)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let source = source_kernel::storage_runtime::open_source_read_write_at_path(&target_root)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    if target_root == layout.published_path() {
        ensure_projection_building(&source, source_id, "projection")?;
    }
    evidence_access::partition_storage_service::replace_from_probe(
        &source,
        &domain::DataSourceId(source_id.to_owned()),
        partitions,
        gpt_disk_guid,
    )
    .map_err(|error| CommandError::internal(error.to_string()))?;
    source
        .persist(PersistMode::SyncAll)
        .map_err(|error| CommandError::internal(error.to_string()))
}

fn mirror_source_records_into_root(
    source_connection: &Connection,
    source_id: &str,
    source_root: &std::path::Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<String, CommandError> {
    generation::check_cancel(cancel)?;
    let started = Instant::now();
    let transaction = source_connection
        .unchecked_transaction()
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let source = source_kernel::storage_runtime::open_source_read_write_at_path(source_root)
        .map_err(|_| CommandError::internal("Fjall source storage is unavailable"))?;
    let catalog_published = catalog_projection_is_published(&source, source_id)?;
    ensure_projection_building(&source, source_id, "projection")?;
    if !catalog_published {
        ::evidence_access::catalog_projection::mirror_catalog_records_from_connection_with_control(
            &transaction,
            &source,
            source_id,
            cancel,
        )?;
    }
    generation::check_cancel(cancel)?;
    mirror_namespace_locators(&transaction, &source, source_id)?;
    generation::check_cancel(cancel)?;
    source
        .partition_projection_publish(source_id)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    generation::check_cancel(cancel)?;
    source
        .persist(PersistMode::SyncAll)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let digest = publish_projection_marker(&source, source_id)?;
    generation::check_cancel(cancel)?;
    transaction
        .commit()
        .map_err(|error| CommandError::internal(error.to_string()))?;
    tracing::info!(
        source_id,
        elapsed_ms = started.elapsed().as_millis(),
        "Fjall catalog projection committed"
    );
    Ok(digest)
}

pub(crate) fn mirror_catalog_records_from_connection(
    connection: &Connection,
    source: &source_kernel::storage_runtime::ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<(), CommandError> {
    ::evidence_access::catalog_projection::mirror_catalog_records_from_connection(
        connection, source, source_id,
    )
}

pub(crate) fn mirror_analysis_records_before_sqlite_commit(
    connection: &Connection,
    source: &source_kernel::storage_runtime::ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<(), CommandError> {
    projections::mirror_timeline(connection, source, source_id)?;
    projections::mirror_artifact_records_only(connection, source, source_id)
}

pub(crate) fn mark_catalog_projection_seeded(
    source: &source_kernel::storage_runtime::ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<(), CommandError> {
    ::evidence_access::catalog_projection::mark_catalog_projection_seeded(source, source_id)
}

pub fn begin_partition_projection(
    case_root: &std::path::Path,
    source_id: &domain::DataSourceId,
) -> Result<(), CommandError> {
    let control = persistence_source::control::opening::open_source_database_read_only(
        &source_kernel::source_db::source_db_path(case_root, source_id),
    )
    .map_err(CommandError::from_service_error)?;
    let root = persistence_source::control::bound_source_generation_root(&control, source_id)
        .map_err(CommandError::from_service_error)?;
    if !root.is_dir() {
        return Ok(());
    }
    let source = source_kernel::source_db::open_fjall_source_for_build(&control, source_id)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    ensure_projection_building(&source, &source_id.0, "projection")
}

#[cfg(test)]
#[path = "../../tests/unit/import_pipeline/fjall_projection.rs"]
mod tests;
