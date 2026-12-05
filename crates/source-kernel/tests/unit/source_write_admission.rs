use super::*;

#[test]
fn reconstruction_writer_requires_case_state_and_supported_platform() {
    let root = tempfile::tempdir().unwrap();
    let case = persistence_sqlite::open_in_memory().unwrap();
    persistence_sqlite::runner::run_all(&case).unwrap();
    case.execute(
        "INSERT INTO cases(id,name) VALUES('case','Case'),('other','Other')",
        [],
    )
    .unwrap();
    let case_id = domain::CaseId("case".into());
    let source = domain::DataSource {
        id: DataSourceId("source".into()),
        name: "Source".into(),
        kind: domain::DataSourceKind::Raw,
        source_path: root.path().join("evidence.raw"),
        imported_at: chrono::Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    let mut storage = DataSourceStorage::source_db("source", Some("linux"), None);
    storage.import_state = "ready_metadata".into();
    DataSourceRepo::new(&case)
        .insert_with_storage(&case_id, &source, &storage)
        .unwrap();
    open_source_db(root.path(), &source.id).unwrap();
    let open = |id: &domain::CaseId| {
        open_reconstruction_source_for_write_by_id(&case, root.path(), id, &source.id)
    };
    for state in ["ready_metadata", "ready"] {
        case.execute(
            "UPDATE data_sources SET import_state=?1 WHERE id='source'",
            [state],
        )
        .unwrap();
        let writer = open(&case_id).unwrap();
        writer
            .connection
            .execute(
                "INSERT OR REPLACE INTO source_meta(key,value) VALUES('writer','admitted')",
                [],
            )
            .unwrap();
    }
    assert!(matches!(
        open(&domain::CaseId("other".into())),
        Err(ReadySourceError::NotFound { .. })
    ));
    for state in ["pending", "importing", "failed"] {
        case.execute(
            "UPDATE data_sources SET import_state=?1 WHERE id='source'",
            [state],
        )
        .unwrap();
        assert!(matches!(
            open(&case_id),
            Err(ReadySourceError::NotReady { .. })
        ));
    }
    case.execute(
        "UPDATE data_sources SET import_state='ready_metadata',platform='macos' WHERE id='source'",
        [],
    )
    .unwrap();
    assert!(matches!(
        open(&case_id),
        Err(ReadySourceError::UnsupportedPlatform { .. })
    ));
}
