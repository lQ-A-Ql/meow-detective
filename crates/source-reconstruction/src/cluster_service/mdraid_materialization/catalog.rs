use std::path::Path;
use std::sync::{atomic::AtomicBool, Arc};

use domain::DataSource;
use evidence_access::storage_pools as mdraid;
use import_core::catalog as catalog_build;
use import_core::catalog::CatalogRequest;
use import_core::catalog::FilesystemFactory;

use evidence_access::storage_pools::MdRaidPlanError;

pub(super) fn enumerate_mdraid_catalog(
    _case_root: &Path,
    source: &DataSource,
    source_conn: &mut persistence_source::SourceWriteSession,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), MdRaidPlanError> {
    let prepared = Arc::new(mdraid::PreparedMdRaidFilesystem::open(
        &source.source_path,
        cancel,
    )?);
    let probe = prepared.probe();
    catalog_build::enumerate_block_catalog(
        CatalogRequest {
            connection: source_conn,
            source,
            probe,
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
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
            }) as FilesystemFactory)
        },
    )?;
    Ok(())
}
