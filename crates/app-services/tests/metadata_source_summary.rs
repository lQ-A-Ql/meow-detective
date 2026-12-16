#[path = "support/evidence_case.rs"]
mod fixture;

#[test]
fn a_metadata_source_keeps_its_capture_and_an_empty_published_catalog() {
    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let connection = case.active.write_session().unwrap();
    let _source = case.source(
        &*connection,
        "source",
        &evidence,
        domain::DataSourceKind::LogicalDirectory,
    );
    persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&*connection)
        .update_import_state(
            &domain::DataSourceId("source".into()),
            "ready_metadata",
            None,
        )
        .unwrap();
    let summaries =
        app_services::evidence::sources(&*connection, &case.active.case_root, &case.active.meta.id)
            .unwrap();
    assert_eq!(summaries.len(), 1);
    let source = &summaries[0];
    assert_eq!(source.import_state.as_deref(), Some("ready_metadata"));
    assert_eq!(source.file_count, Some(0));
    assert_eq!(source.capture.as_ref().unwrap().source.source_id, "source");
    assert!(!source.catalog_generation.as_ref().unwrap().is_empty());
    assert!(source.partitions.is_empty());
}
