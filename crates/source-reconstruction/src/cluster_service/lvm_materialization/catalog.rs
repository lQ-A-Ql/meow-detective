use std::sync::{atomic::AtomicBool, Arc};

use domain::DataSource;
use evidence_access::datasource_service as catalog_build;
use evidence_access::datasource_service::CatalogRequest;
use evidence_access::datasource_service::FilesystemFactory;
use evidence_access::file_service::FileServiceError;
use evidence_access::storage_pools as lvm;
use persistence_sqlite::DbError;
use source_kernel::resources::ResourceError;

use evidence_access::storage_pools::LvmPlanError;

pub(super) fn enumerate_lvm_catalog(
    source: &DataSource,
    source_conn: &mut persistence_source::SourceWriteSession,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), LvmPlanError> {
    let prepared = Arc::new(lvm::PreparedLvmFilesystem::open(
        &source.source_path,
        cancel,
    )?);
    let probe = prepared.probe()?;
    catalog_build::enumerate_block_catalog(
        CatalogRequest {
            connection: source_conn,
            source,
            probe: &probe,
            reader_bytes: 0,
            cancel,
            deadline_unix_ms,
        },
        |candidate| {
            let prepared = Arc::clone(&prepared);
            let candidate = candidate.clone();
            Ok(Arc::new(move || {
                prepared
                    .filesystem(&candidate)
                    .map_err(catalog_reader_error)
            }) as FilesystemFactory)
        },
    )?;
    Ok(())
}

fn catalog_reader_error(error: FileServiceError) -> DbError {
    match error {
        FileServiceError::Io(error) => ResourceError::find(&error)
            .copied()
            .map_or(error, ResourceError::into_io)
            .into(),
        error => DbError::System(error.to_string()),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/cluster_service/lvm_catalog_reader.rs"]
mod tests;
