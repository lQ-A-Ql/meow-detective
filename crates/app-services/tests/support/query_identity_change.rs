pub fn advance(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case: &domain::CaseId,
    source: &domain::DataSourceId,
) -> persistence_sqlite::DbResult<()> {
    let repository =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(connection);
    let (_, mut content) = repository.current(&case.0, &source.0)?;
    content.acquisition_id =
        domain::structure::AcquisitionId::new(format!("{}:replaced", source.0))
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    repository
        .bind(&case.0, &source.0, &content, true)
        .map(|_| ())
}

pub fn clone_generation(
    connection: &(impl persistence_source::SourceWriteAccess + ?Sized),
    source: &domain::DataSourceId,
    name: &str,
) -> persistence_sqlite::DbResult<()> {
    let store = persistence_source::runtime::require_source_store_for_write(connection)?;
    let parent = store.database().path().parent().ok_or_else(|| {
        persistence_sqlite::DbError::System("source generation has no parent".into())
    })?;
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let (generation, verified) =
        persistence_source::store::test_fixtures::clone_verified_generation_with_control(
            &store,
            &store.database().read_snapshot(),
            &source.0,
            parent.join(name),
            Default::default(),
            &cancel,
            |_| {},
        )
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    verified
        .seal(&generation, "query-generation-replacement", &cancel)
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    drop(generation);
    persistence_source::control::generation::bind_generation(connection, name)
}
