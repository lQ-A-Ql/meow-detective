use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use source_kernel::{source_db::GlobalFileId, source_runtime::read_scope::SourceReadScope};

use super::{RegistryBrowserContext, RegistryBrowserError};

pub(super) fn bind(
    context: &RegistryBrowserContext<'_>,
    source: &rusqlite::Connection,
    global: &GlobalFileId,
    mut scope: SourceReadScope,
    logs: &mut [super::companion_logs::LogSource],
) -> Result<SourceReadScope, RegistryBrowserError> {
    let repository = DataSourceRepo::new(context.case_conn);
    let kind = repository
        .source_kind(&global.data_source_id)
        .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
    let paths = match kind {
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
            let mut paths = vec![evidence_access::file_service::get_file_path_for_entry(
                &mut reader,
                &global.local_id.0,
            )
            .map_err(|_| RegistryBrowserError::SourceUnavailable)?];
            for log in logs {
                if log.metadata.status != domain::registry_browser::RegistryLogStatus::NotSelected {
                    continue;
                }
                let entry = log.entry.as_ref().expect("selected registry log entry");
                match evidence_access::file_service::get_file_path_for_entry(
                    &mut reader,
                    &entry.id.0,
                ) {
                    Ok(path) => paths.push(path),
                    Err(_) => {
                        log.metadata.status =
                            domain::registry_browser::RegistryLogStatus::Unavailable
                    }
                }
            }
            paths
        }
        domain::DataSourceKind::LogicalArchive => vec![std::path::PathBuf::from(
            repository
                .source_path(&global.data_source_id)
                .map_err(|_| RegistryBrowserError::SourceUnavailable)?,
        )],
        _ => Vec::new(),
    };
    if !paths.is_empty() {
        scope = scope
            .with_backing_files(&paths)
            .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
    }
    Ok(scope)
}
