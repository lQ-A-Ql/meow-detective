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
    let plan = mdraid::read_mdraid_descriptor(&source.source_path)?;
    let probe = mdraid::probe_mdraid_filesystems(&source.source_path, cancel)?;
    let reader_bytes = mdraid::mdraid_reader_content_bytes(&plan);
    catalog_build::enumerate_catalog(
        CatalogRequest {
            connection: source_conn,
            source,
            probe: &probe,
            reader_bytes,
            cancel,
        },
        |candidate| {
            let descriptor = source.source_path.clone();
            let candidate = candidate.clone();
            Ok(Arc::new(move || {
                mdraid::open_mdraid_filesystem(&descriptor, &candidate)
                    .map(|filesystem| filesystem as Box<dyn evidence_core::FileSystemReader>)
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
            }) as FilesystemFactory)
        },
    )?;
    Ok(())
}
