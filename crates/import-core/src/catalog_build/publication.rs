use persistence_source::publication::catalog_publication::{
    self as publication, StructureBuildRequest, StructurePublicationError,
};

pub fn build_and_publish<E>(
    request: &StructureBuildRequest<'_>,
    map_error: impl Fn(StructurePublicationError) -> E,
    populate: impl FnOnce(&rusqlite::Connection) -> Result<(), E>,
) -> Result<(), E>
where
    E: From<persistence_sqlite::DbError>,
{
    publication::ensure_not_cancelled(request.cancel).map_err(&map_error)?;
    if publication::recover_prepared_publication(request).map_err(&map_error)? {
        return Ok(());
    }
    let source = persistence_source::publication::open_fresh_source_build_db(
        request.case_root,
        &request.source.id,
        request.attempt.attempt_id(),
    )?;
    let result = (|| {
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&source)
            .upsert_source_local_metadata(request.case_id, request.source)?;
        populate(&source)?;
        publication::ensure_not_cancelled(request.cancel).map_err(&map_error)?;
        request
            .attempt
            .refresh(request.case_conn, &request.source.id, request.fingerprint)
            .map_err(&map_error)?;
        let digest = publication::seal_catalog(request, &source).map_err(&map_error)?;
        persistence_source::publication::finalize_source_build_db(&source)?;
        Ok(digest)
    })();
    drop(source);
    match result {
        Ok(digest) => publication::publish_build(request, &digest).map_err(map_error),
        Err(error) => {
            publication::discard_unpublished_catalog_build(
                request.case_conn,
                request.case_root,
                &request.source.id,
                request.attempt.attempt_id(),
            )
            .map_err(map_error)?;
            Err(error)
        }
    }
}
