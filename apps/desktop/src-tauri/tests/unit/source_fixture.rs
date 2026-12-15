pub(crate) fn seal_source(
    connection: &rusqlite::Connection,
    source_id: &domain::DataSourceId,
) -> persistence_sqlite::DbResult<()> {
    use persistence_source::store::{
        test_fixtures::{KeyPart, KeyspaceName, VersionedEnvelope},
        PersistMode,
    };
    let root = persistence_sqlite::connection::case_root_from_connection(connection)?
        .expect("fixture source belongs to a case workspace");
    let case = persistence_sqlite::open_existing(&root.join("app.db"))?;
    let case_id =
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(connection)
            .case_id(source_id)?;
    let sources =
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(connection);
    let kind = sources.source_kind(source_id)?;
    let content = if matches!(
        kind,
        domain::DataSourceKind::Raw | domain::DataSourceKind::E01
    ) {
        Some(
            evidence_access::source_runtime::content::capture(
                std::path::Path::new(&sources.source_path(source_id)?),
                &kind,
                &std::sync::atomic::AtomicBool::new(false),
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?,
        )
    } else {
        None
    };
    let size = if let Some(content) = &content {
        content.logical_size
    } else {
        persistence_source::repositories::file_repo::FileRepo::new(connection)
            .find_by_data_source(source_id)?
            .iter()
            .filter_map(|entry| entry.size)
            .sum()
    };
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&case)
            .bind(
                &case_id.0,
                &source_id.0,
                &domain::structure::SourceRevisionContent::observed(
                    domain::structure::AcquisitionId::new("desktop-fixture").unwrap(),
                    size,
                    content.as_ref().map(|content| content.metadata_identity()),
                ),
                true,
            )?;
    if let Some(content) = &content {
        evidence_access::source_runtime::content::persist_registered_content(
            connection, &reference, content,
        )?;
    }
    let source = persistence_source::runtime::open_source_for_build(connection, source_id)
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let key = persistence_source::store::test_fixtures::encode_key(
        "projection",
        &[KeyPart::Text(source_id.0.clone())],
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let marker = VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{}", source_id.0),
        &source_id.0,
        1,
        source_id.0.as_bytes().to_vec(),
    );
    let receipt = source
        .write_envelope(KeyspaceName::Meta, key, &marker, PersistMode::SyncAll)
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    persistence_source::store::seal_source_generation_with_control(
        source.source_store(),
        &source_id.0,
        "desktop-fixture",
        &hex::encode(receipt.batch_digest),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .map(|_| ())
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
}
