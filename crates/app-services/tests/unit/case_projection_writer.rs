use super::lock_writer;

#[test]
fn overview_rejects_a_source_registered_by_another_connection_between_counts() {
    use domain::error::ServiceErrorCategory;
    use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
    use persistence_sqlite::{repositories::DataSourceRepo, CaseReadSession, CaseWriteSession};

    let root = testing::fixtures::workspace();
    let active = crate::cases::create_case(root.path(), "overview", None).unwrap();
    let reader = CaseReadSession::open(&active.db_path()).unwrap();
    let case = &active.meta.id;
    let error = super::read_consistent_overview(&reader, &active.case_root, &case.0, || {
        assert!(DataSourceRepo::new(&reader).find_by_case(case)?.is_empty());
        let db = active.db_path();
        std::thread::scope(|threads| {
            threads
                .spawn(move || {
                    let writer = CaseWriteSession::open_existing(&db).unwrap();
                    let source = DataSource {
                        id: DataSourceId("pending".into()),
                        name: "pending".into(),
                        kind: DataSourceKind::LogicalDirectory,
                        source_path: db.parent().unwrap().to_path_buf(),
                        imported_at: chrono::Utc::now(),
                        provenance: DataSourceProvenance::unknown(),
                    };
                    let storage = persistence_source::control::source_storage(
                        &source.id.0,
                        Some("linux"),
                        None,
                    );
                    DataSourceRepo::new(&writer)
                        .insert_with_storage(case, &source, &storage)
                        .unwrap();
                })
                .join()
                .unwrap();
        });
        Ok::<_, crate::case_overview::CaseOverviewError>(())
    })
    .unwrap_err();
    assert_eq!(error.code(), Some("EVIDENCE_BINDING_CHANGED"));
}

#[test]
fn writer_excludes_reopening_the_same_case_and_releases_on_drop() {
    let first = testing::fixtures::workspace();
    let second = testing::fixtures::workspace();
    let owner = lock_writer(first.path()).unwrap();
    let other = lock_writer(second.path()).unwrap();
    assert_eq!(other.root(), second.path());
    let alias = first.path().join(".");
    let conflict = lock_writer(&alias)
        .err()
        .expect("case already has a writer");
    assert_eq!(conflict.kind(), std::io::ErrorKind::WouldBlock);
    drop(owner);
    assert!(lock_writer(&alias).is_ok());
}
