pub fn open(
    case_connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    active: &source_kernel::source_db::ActiveCase,
    source_id: &domain::DataSourceId,
) -> persistence_source::SourceWriteSession {
    let source = persistence_sqlite::repositories::DataSourceRepo::new(case_connection)
        .find_by_case(&active.meta.id)
        .unwrap()
        .into_iter()
        .find(|source| source.id == *source_id)
        .unwrap();
    let connection =
        persistence_source::SourceWriteSession::open_or_create(&active.case_root, source_id)
            .unwrap();
    persistence_source::repositories::DataSourceRepo::new(&connection)
        .upsert_source_local_metadata(&active.meta.id, &source)
        .unwrap();
    connection
}
