use evidence_core::{ArchiveFsReader, FileSystemReader, LogicalFsReader};

use crate::import_pipeline::context::ImportJobContext;
use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
use evidence_access::file_service;
use source_kernel::resources::{current_pool, MemoryCharge, ResourceError, Resources};

pub(super) fn enumerate_logical_source(
    ctx: &ImportJobContext<'_>,
    data_source: &domain::DataSource,
) -> Result<file_service::EnumerationStats, CatalogBuildError> {
    let pool = current_pool();
    let mut archive_index = MemoryCharge::default();
    let fs: Box<dyn FileSystemReader> = match ctx.import_config.kind {
        domain::DataSourceKind::LogicalDirectory => Box::new(LogicalFsReader::open_with_control(
            &ctx.import_config.source_path,
            &data_source.name,
            std::sync::Arc::clone(ctx.options.cancel_token),
            ctx.options.deadline_unix_ms,
        )?),
        domain::DataSourceKind::LogicalArchive => Box::new(ArchiveFsReader::open_for_catalog(
            &ctx.import_config.source_path,
            &data_source.name,
            std::sync::Arc::clone(ctx.options.cancel_token),
            ctx.options.deadline_unix_ms,
            &mut |bytes| {
                archive_index
                    .grow(&pool, bytes)
                    .map_err(ResourceError::into_io)
            },
            &mut |bytes| {
                pool.try_acquire(
                    Resources {
                        bytes: bytes as u64,
                        ..Resources::default()
                    },
                    None,
                )
                .map(|hold| Some(Box::new(hold) as Box<dyn Send + Sync>))
                .map_err(ResourceError::into_io)
            },
        )?),
        _ => return Err(CatalogBuildError::UnsupportedSourceKind),
    };
    let source_conn = ctx.source_connection()?;
    let layout = persistence_source::store::SourceBuildLayout::for_case_source(
        ctx.case_root,
        &data_source.id.0,
        &ctx.job_id.0,
    )?;
    let target = if layout.published_path().is_dir() {
        layout.published_path()
    } else {
        layout.build_path()
    };
    std::fs::create_dir_all(&target)?;
    let catalog = persistence_source::runtime::open_source_read_write_at_path(target)?;
    let progress = |percent: u32| {
        super::super::emit::emit_job_progress(
            ctx.event_sink(),
            &ctx.job_id.0,
            25 + percent.min(100) * 45 / 100,
            "Enumerating logical source",
        );
    };
    let result = file_service::enumerate_filesystem_with_root_name_and_cancel_with_catalog(
        source_conn,
        &data_source.id,
        fs.as_ref(),
        None,
        Some(&progress),
        Some(ctx.options.cancel_token),
        ctx.options.deadline_unix_ms,
        &catalog,
    );
    if ctx.cancel_requested() {
        return Err(CatalogBuildError::Cancelled);
    }
    result.map_err(CatalogBuildError::from)
}
