use std::path::Path;
use std::sync::{atomic::AtomicBool, Arc};

use domain::DataSource;
use evidence_access::mdraid;
use import_core::catalog_build::{self, CatalogRequest, FilesystemFactory};

use super::MdRaidPlanError;

pub(super) fn enumerate_mdraid_catalog(
    _case_root: &Path,
    source: &DataSource,
    source_conn: &rusqlite::Connection,
    cancel: &AtomicBool,
) -> Result<(), MdRaidPlanError> {
    let prepared = Arc::new(mdraid::PreparedMdRaidFilesystem::open(
        &source.source_path,
        cancel,
    )?);
    let probe = prepared.probe();
    catalog_build::enumerate_catalog(
        CatalogRequest {
            connection: source_conn,
            source,
            probe,
            reader_bytes: 0,
            cancel,
        },
        |candidate| {
            let prepared = Arc::clone(&prepared);
            let candidate = candidate.clone();
            Ok(Arc::new(move || {
                prepared
                    .filesystem(&candidate)
                    .map(|filesystem| filesystem as Box<dyn evidence_core::FileSystemReader>)
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
            }) as FilesystemFactory)
        },
    )?;
    Ok(())
}
