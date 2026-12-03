use domain::{CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use evidence_access::file_service::{get_data_source_for_case, get_data_sources_for_case};
use persistence_sqlite::repositories::datasource_repo::{DataSourceRepo, DataSourceStorage};

#[test]
fn a_source_summary_does_not_build_an_unrelated_source_summary() {
    let root = tempfile::tempdir().unwrap();
    let conn = persistence_sqlite::open_or_create(&root.path().join("app.db")).unwrap();
    persistence_sqlite::runner::run_all(&conn).unwrap();
    let case = CaseId("case-summary".into());
    conn.execute(
        "INSERT INTO cases(id,name) VALUES(?1,'Source summary')",
        [&case.0],
    )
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
        let storage = DataSourceStorage::source_db(id, Some(platform), None);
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
