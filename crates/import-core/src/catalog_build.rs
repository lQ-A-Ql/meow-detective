use domain::DataSource;
use evidence_access::{
    datasource_service::{ImageFilesystemCandidate, ImageFilesystemKind, ImageFilesystemProbe},
    file_service::{self, EnumerationStats},
};
use persistence_sqlite::{DbError, DbResult};
use std::sync::atomic::{AtomicBool, Ordering};

mod publication;
pub use publication::build_and_publish;

pub use evidence_access::file_service::catalog_walk::FilesystemFactory;

pub struct CatalogRequest<'a> {
    pub connection: &'a rusqlite::Connection,
    pub source: &'a DataSource,
    pub probe: &'a ImageFilesystemProbe,
    pub reader_bytes: u64,
    pub cancel: &'a AtomicBool,
}

pub fn enumerate_catalog(
    request: CatalogRequest<'_>,
    factory: impl Fn(&ImageFilesystemCandidate) -> DbResult<FilesystemFactory>,
) -> DbResult<()> {
    let candidates = request
        .probe
        .candidates
        .iter()
        .filter(|candidate| candidate.kind != ImageFilesystemKind::LvmPool)
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return Err(DbError::System(
            "Prepared source has no readable filesystem".into(),
        ));
    }
    persistence_source::detail::open_store_for_write(request.connection)?;
    let storage = source_kernel::source_db::open_fjall_source_for_build(
        request.connection,
        &request.source.id,
    )
    .map_err(|error| DbError::System(error.to_string()))?;
    evidence_access::partition_storage_service::replace_from_probe(
        &storage,
        &request.source.id,
        &request.probe.partitions,
        request.probe.gpt_disk_guid.as_deref(),
    )
    .map_err(|error| DbError::System(error.to_string()))?;
    for candidate in candidates {
        if request.cancel.load(Ordering::Acquire) {
            return Err(DbError::System("Catalog enumeration cancelled".into()));
        }
        let index = candidate
            .partition_index
            .ok_or_else(|| DbError::System("Filesystem partition identity is missing".into()))?;
        let name = crate::import_pipeline::partition::format_partition_root_name(candidate);
        enumerate_partition(
            request.connection,
            request.source,
            index,
            &name,
            factory(candidate)?,
            request.reader_bytes,
            request.cancel,
        )?;
    }
    Ok(())
}

pub fn enumerate_partition(
    connection: &rusqlite::Connection,
    source: &DataSource,
    index: usize,
    name: &str,
    factory: FilesystemFactory,
    reader_bytes: u64,
    cancel: &AtomicBool,
) -> DbResult<EnumerationStats> {
    use source_kernel::resource_budget::{global_pool, Resources, ENUMERATION_BYTES, MIB};
    let pool = global_pool();
    let per_worker = reader_bytes.saturating_add(16 * MIB);
    let workers = source_kernel::resource_budget::default_cpu_budget().min(
        (pool.available().bytes.saturating_sub(ENUMERATION_BYTES) / per_worker).max(1) as usize,
    );
    let _permit = pool
        .acquire(
            Resources {
                bytes: ENUMERATION_BYTES.saturating_add(per_worker.saturating_mul(workers as u64)),
                workers: workers as u64,
                catalogs: 1,
                ..Default::default()
            },
            Some(cancel),
        )
        .map_err(|error| DbError::System(error.to_string()))?;
    let root = file_service::insert_partition_placeholder_root(
        connection, &source.id, index, name, "pending",
    )?;
    let stats = file_service::enumerate_partition_parallel_with_factory(
        connection,
        &root,
        workers,
        factory,
        name,
        None,
        Some(cancel),
    )?;
    if stats.incomplete_catalog_diagnostic_count() != 0 {
        return Err(DbError::System("Filesystem catalog is incomplete".into()));
    }
    Ok(stats)
}
