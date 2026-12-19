use crate::{
    datasource_service::{ImageFilesystemCandidate, ImageFilesystemKind, ImageFilesystemProbe},
    file_service::{self, EnumerationStats},
};
use domain::DataSource;
use persistence_sqlite::{DbError, DbResult};
use std::sync::atomic::AtomicBool;

pub(crate) mod admission;
mod publication;
pub use publication::build_and_publish;

pub use crate::file_service::FilesystemFactory;

pub struct CatalogRequest<'a> {
    pub connection: &'a mut persistence_source::SourceWriteSession,
    pub source: &'a DataSource,
    pub probe: &'a ImageFilesystemProbe,
    pub reader_bytes: u64,
    pub cancel: &'a AtomicBool,
    pub deadline_unix_ms: Option<u64>,
}

pub fn enumerate_catalog(
    request: CatalogRequest<'_>,
    factory: impl Fn(&ImageFilesystemCandidate) -> DbResult<FilesystemFactory>,
) -> DbResult<()> {
    if !request
        .probe
        .candidates
        .iter()
        .any(|candidate| candidate.kind != ImageFilesystemKind::LvmPool)
    {
        return Err(DbError::System(
            "Prepared source has no readable filesystem".into(),
        ));
    }
    enumerate_block_catalog(request, factory)
}

pub fn enumerate_block_catalog(
    request: CatalogRequest<'_>,
    factory: impl Fn(&ImageFilesystemCandidate) -> DbResult<FilesystemFactory>,
) -> DbResult<()> {
    persistence_source::runtime::open_store_for_write(request.connection)?;
    let storage =
        persistence_source::runtime::open_source_for_build(request.connection, &request.source.id)
            .map_err(|error| DbError::System(error.to_string()))?;
    crate::datasource_service::replace_partitions_from_probe(
        &storage,
        &request.source.id,
        &request.probe.partitions,
        request.probe.gpt_disk_guid.as_deref(),
    )
    .map_err(|error| DbError::System(error.to_string()))?;
    for candidate in request
        .probe
        .candidates
        .iter()
        .filter(|candidate| candidate.kind != ImageFilesystemKind::LvmPool)
    {
        evidence_core::reader::check_read_control(request.cancel, request.deadline_unix_ms)?;
        let index = candidate
            .partition_index
            .ok_or_else(|| DbError::System("Filesystem partition identity is missing".into()))?;
        let name = format_partition_root_name(candidate);
        enumerate_partition(
            request.connection,
            request.source,
            index,
            &name,
            factory(candidate)?,
            request.reader_bytes,
            request.cancel,
            request.deadline_unix_ms,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn enumerate_partition(
    connection: &mut persistence_source::SourceWriteSession,
    source: &DataSource,
    index: usize,
    name: &str,
    factory: FilesystemFactory,
    reader_bytes: u64,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> DbResult<EnumerationStats> {
    let mut admitted = admission::prepare_readers(
        &factory,
        source_kernel::resources::default_cpu_budget(),
        reader_bytes,
        source_kernel::resources::ENUMERATION_BYTES,
        None,
        cancel,
    )?;
    let root = file_service::insert_partition_placeholder_root(
        connection, &source.id, index, name, "pending",
    )?;
    let stats = file_service::enumerate_partition_parallel_with_readers(
        connection,
        &root,
        std::mem::take(&mut admitted.readers),
        name,
        None,
        Some(cancel),
        deadline_unix_ms,
    )?;
    if stats.incomplete_catalog_diagnostic_count() != 0 {
        return Err(DbError::System("Filesystem catalog is incomplete".into()));
    }
    Ok(stats)
}

use crate::datasource_service;
pub fn format_partition_root_name(
    candidate: &datasource_service::ImageFilesystemCandidate,
) -> String {
    let fs_label = candidate.kind.as_str();
    match candidate.partition_index {
        Some(index) => datasource_service::partition_display_name(
            index,
            fs_label,
            candidate.partition_name.as_deref(),
            None,
        ),
        None => {
            datasource_service::volume_display_name(fs_label, candidate.partition_name.as_deref())
        }
    }
}
