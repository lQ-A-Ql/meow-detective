use persistence_sqlite::{
    repositories::{
        catalog_publication_repo::{seal_for, CatalogPublicationRepo},
        processing_phase_repo::{
            DataSourceProcessingPhaseRepo, ProcessingPhase, ProcessingPhaseClaim,
        },
    },
    test_fixtures::{insert_case, metadata},
    CaseWriteSession,
};

fn setup() -> CaseWriteSession {
    let session = CaseWriteSession::open_in_memory().expect("open database");
    session.run_migrations().expect("run migrations");
    insert_case(&session, "case-1", "Catalog publication tests").expect("insert case");
    metadata::insert_catalog_publication_source(
        &session,
        "case-1",
        "source-1",
        persistence_source::control::latest_source_schema_version(),
    )
    .expect("insert data source");
    session
}

#[test]
fn publication_seal_is_claimed_and_finalized_only_for_current_attempt() {
    let connection = setup();
    let data_source_id = domain::DataSourceId("source-1".to_string());
    let input_fingerprint = "a".repeat(64);
    let claim = DataSourceProcessingPhaseRepo::new(&connection)
        .claim(
            &data_source_id,
            ProcessingPhase::Catalog,
            1,
            &input_fingerprint,
            "owner-1",
        )
        .expect("claim catalog");
    let ProcessingPhaseClaim::Acquired(attempt) = claim else {
        panic!("catalog claim was not acquired");
    };
    let path = "sources/source-1/source.db";
    let digest = "b".repeat(64);
    let publication = CatalogPublicationRepo::new(&connection)
        .prepare(
            &data_source_id,
            attempt.attempt_id.as_deref().unwrap_or_default(),
            &input_fingerprint,
            path,
            &digest,
        )
        .expect("prepare publication");
    assert_eq!(
        publication.seal,
        seal_for(
            &data_source_id.0,
            attempt.attempt_id.as_deref().unwrap_or_default(),
            &input_fingerprint,
            path,
            &digest
        )
    );
    let published = CatalogPublicationRepo::new(&connection)
        .mark_published(
            &data_source_id,
            attempt.attempt_id.as_deref().unwrap_or_default(),
            &publication.seal,
        )
        .expect("mark publication published");
    assert_eq!(published.state, "published");
    assert!(CatalogPublicationRepo::new(&connection)
        .is_published(&data_source_id, &input_fingerprint, path, &digest)
        .expect("check publication"));
}

#[test]
fn published_seal_cannot_be_replaced_by_a_different_attempt() {
    let connection = setup();
    let data_source_id = domain::DataSourceId("source-1".to_string());
    let first_fingerprint = "a".repeat(64);
    let first_claim = DataSourceProcessingPhaseRepo::new(&connection)
        .claim(
            &data_source_id,
            ProcessingPhase::Catalog,
            1,
            &first_fingerprint,
            "owner-1",
        )
        .expect("claim first catalog");
    let ProcessingPhaseClaim::Acquired(first_attempt) = first_claim else {
        panic!("first catalog claim was not acquired");
    };
    let path = "sources/source-1/source.db";
    let digest = "b".repeat(64);
    let first = CatalogPublicationRepo::new(&connection)
        .prepare(
            &data_source_id,
            first_attempt.attempt_id.as_deref().unwrap_or_default(),
            &first_fingerprint,
            path,
            &digest,
        )
        .expect("prepare first publication");
    CatalogPublicationRepo::new(&connection)
        .mark_published(
            &data_source_id,
            first_attempt.attempt_id.as_deref().unwrap_or_default(),
            &first.seal,
        )
        .expect("publish first publication");

    let same_attempt = CatalogPublicationRepo::new(&connection).prepare(
        &data_source_id,
        first_attempt.attempt_id.as_deref().unwrap_or_default(),
        &first_fingerprint,
        path,
        &digest,
    );
    assert!(same_attempt.is_err());

    let second = CatalogPublicationRepo::new(&connection).prepare(
        &data_source_id,
        "second-attempt",
        &"c".repeat(64),
        path,
        &"d".repeat(64),
    );
    assert!(second.is_err());
}
