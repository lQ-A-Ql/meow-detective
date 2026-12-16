use super::error::CatalogBuildError;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, linux_import_set_repo::LinuxImportSetRepo,
};

pub(super) fn persist_failed_import(
    conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    data_source_id: &domain::DataSourceId,
    error: &CatalogBuildError,
) -> Result<(), CatalogBuildError> {
    let state = if error.category() == ErrorCategory::Cancelled {
        "cancelled"
    } else {
        "failed"
    };
    let diagnostic = error.to_string();
    DataSourceRepo::new(conn).update_import_state(data_source_id, state, Some(&diagnostic))?;
    let import_set_repo = LinuxImportSetRepo::new(conn);
    if import_set_repo.has_member_source(&data_source_id.0)? {
        import_set_repo.update_member_state_by_source(
            &data_source_id.0,
            state,
            Some(&diagnostic),
        )?;
    }
    Ok(())
}
