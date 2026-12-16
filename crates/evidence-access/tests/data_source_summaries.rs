use domain::{CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use evidence_access::file_service::{get_data_source_for_case, get_data_sources_for_case};
use persistence_sqlite::repositories::case_repo::CaseRepo;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;

#[test]
fn a_source_summary_does_not_build_an_unrelated_source_summary() {
    let root = tempfile::tempdir().unwrap();
    let conn =
        persistence_sqlite::CaseWriteSession::open_or_create(&root.path().join("app.db")).unwrap();
    conn.run_migrations().unwrap();
    let case = CaseId("case-summary".into());
    CaseRepo::new(&conn)
        .create(&domain::CaseMeta {
            id: case.clone(),
            name: "Source summary".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .unwrap();
    for (id, platform) in [("selected", "windows"), ("other", "unknown")] {
        let source = DataSource {
            id: DataSourceId(id.into()),
            name: id.into(),
            kind: DataSourceKind::Raw,
            source_path: root.path().join(format!("{id}.raw")),
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let storage = persistence_source::control::source_storage(id, Some(platform), None);
        DataSourceRepo::new(&conn)
            .insert_with_storage(&case, &source, &storage)
            .unwrap();
    }
    assert!(get_data_sources_for_case(&conn, root.path(), &case).is_err());
    let summary =
        get_data_source_for_case(&conn, root.path(), &case, &DataSourceId("selected".into()))
            .unwrap();
    assert_eq!(summary.id, "selected");
    assert_eq!(summary.platform, "windows");
    assert_eq!(summary.file_count, None);
    assert!(get_data_source_for_case(
        &conn,
        root.path(),
        &CaseId("other-case".into()),
        &DataSourceId("selected".into())
    )
    .is_err());
}
