use super::*;

#[test]
fn reconstruction_writer_requires_case_state_and_supported_platform() {
    let root = tempfile::tempdir().unwrap();
    let case = case_connection();
    persistence_sqlite::test_fixtures::insert_case(&case, "case", "Case").unwrap();
    persistence_sqlite::test_fixtures::insert_case(&case, "other", "Other").unwrap();
    let case_id = domain::CaseId("case".into());
    let source = domain::DataSource {
        id: DataSourceId("source".into()),
        name: "Source".into(),
        kind: domain::DataSourceKind::Raw,
        source_path: root.path().join("evidence.raw"),
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage("source", Some("linux"), None);
    storage.import_state = "ready_metadata".into();
    DataSourceRepo::new(&case)
        .insert_with_storage(&case_id, &source, &storage)
        .unwrap();
    open_source_db(root.path(), &source.id).unwrap();
    let open = |id: &domain::CaseId| {
        open_reconstruction_source_for_write_by_id(&case, root.path(), id, &source.id)
    };
    for state in ["ready_metadata", "ready"] {
        DataSourceRepo::new(&case)
            .update_import_state(&source.id, state, None)
            .unwrap();
        let writer = open(&case_id).unwrap();
        SourceMetaRepo::new(&writer.connection)
            .write("writer", "admitted")
            .unwrap();
    }
    assert!(matches!(
        open(&domain::CaseId("other".into())),
        Err(ReadySourceError::NotFound { .. })
    ));
    for state in ["pending", "importing", "failed"] {
        DataSourceRepo::new(&case)
            .update_import_state(&source.id, state, None)
            .unwrap();
        assert!(matches!(
            open(&case_id),
            Err(ReadySourceError::NotReady { .. })
        ));
    }
    DataSourceRepo::new(&case)
        .update_import_state(&source.id, "ready_metadata", None)
        .unwrap();
    persistence_sqlite::test_fixtures::metadata::set_source_platform(&case, &source.id, "macos")
        .unwrap();
    assert!(matches!(
        open(&case_id),
        Err(ReadySourceError::UnsupportedPlatform { .. })
    ));
}
