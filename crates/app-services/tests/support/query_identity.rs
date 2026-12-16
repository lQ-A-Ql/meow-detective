pub fn register(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case: &domain::CaseId,
    source: &domain::DataSourceId,
) -> persistence_sqlite::DbResult<domain::structure::SourceRevisionRef> {
    let content = domain::structure::SourceRevisionContent::observed(
        domain::structure::AcquisitionId::new(source.0.clone())
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?,
        0,
        None,
    );
    persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(connection)
        .bind(&case.0, &source.0, &content, false)
}
