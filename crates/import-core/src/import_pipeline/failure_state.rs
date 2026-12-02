use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, linux_import_set_repo::LinuxImportSetRepo,
};
use transport::CommandError;

pub(super) fn persist_failed_import(
    conn: &rusqlite::Connection,
    data_source_id: &domain::DataSourceId,
    error: &CommandError,
) -> Result<(), CommandError> {
    let state = if error.category == "cancelled" {
        "cancelled"
    } else {
        "failed"
    };
    let diagnostic = error.to_string();
    DataSourceRepo::new(conn)
        .update_import_state(data_source_id, state, Some(&diagnostic))
        .map_err(CommandError::from_service_error)?;
    let import_set_repo = LinuxImportSetRepo::new(conn);
    if import_set_repo
        .has_member_source(&data_source_id.0)
        .map_err(CommandError::from_service_error)?
    {
        import_set_repo
            .update_member_state_by_source(&data_source_id.0, state, Some(&diagnostic))
            .map_err(CommandError::from_service_error)?;
    }
    Ok(())
}
