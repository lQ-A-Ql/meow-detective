use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use source_kernel::{source_db::GlobalFileId, source_runtime::read_scope::SourceReadScope};

use super::{RegistryBrowserContext, RegistryBrowserError};

pub(super) fn bind(
    context: &RegistryBrowserContext<'_>,
    source: &rusqlite::Connection,
    global: &GlobalFileId,
    mut scope: SourceReadScope,
) -> Result<SourceReadScope, RegistryBrowserError> {
    let repository = DataSourceRepo::new(context.case_conn);
    let kind = repository
        .source_kind(&global.data_source_id)
        .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
    let path = match kind {
        domain::DataSourceKind::LogicalDirectory => {
            let mut reader = evidence_access::file_service::SourceReadContext::new(
                source,
                context.case_conn,
                context.case_root,
                context.case_id,
                &global.data_source_id,
            )
            .with_read_scope(scope.clone())
            .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
            Some(
                evidence_access::file_service::get_file_path_for_entry(
                    &mut reader,
                    &global.local_id.0,
                )
                .map_err(|_| RegistryBrowserError::SourceUnavailable)?,
            )
        }
        domain::DataSourceKind::LogicalArchive => Some(std::path::PathBuf::from(
            repository
                .source_path(&global.data_source_id)
                .map_err(|_| RegistryBrowserError::SourceUnavailable)?,
        )),
        _ => None,
    };
    if let Some(path) = path {
        scope = scope
            .with_backing_files(&[path])
            .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
    }
    Ok(scope)
}
