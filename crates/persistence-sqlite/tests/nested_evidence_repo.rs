use domain::{DataSourceId, NestedEvidenceLineage};
use persistence_sqlite::{
    repositories::NestedEvidenceRepo,
    test_fixtures::{insert_case, insert_nested_range, insert_source},
    CaseWriteSession,
};

fn parent_source() -> CaseWriteSession {
    let conn = CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    insert_case(&conn, "case", "Case").unwrap();
    insert_source(&conn, "case", "parent", "Parent VHD", "raw", "parent.raw").unwrap();
    conn
}

#[test]
fn lineage_round_trips_proved_range() {
    let conn = parent_source();
    let value = NestedEvidenceLineage {
        parent_data_source_id: DataSourceId("parent".into()),
        nested_file_path: "disk.vhd".into(),
        parent_file_id: Some("file-1".into()),
        derived_data_source_id: None,
        offset: 0,
        length: 4096,
        probe_kind: "vhd-fixed-range".into(),
    };
    let repo = NestedEvidenceRepo::new(&conn);
    repo.upsert(&value).unwrap();
    let rows = repo.find_by_parent(&value.parent_data_source_id).unwrap();
    assert_eq!(rows, vec![value]);
}

#[test]
fn lineage_finds_derivations_for_one_case_with_parent_metadata() {
    let conn = parent_source();
    insert_source(
        &conn,
        "case",
        "derived",
        "Nested VHD",
        "nested_range",
        "nested",
    )
    .unwrap();
    let repo = NestedEvidenceRepo::new(&conn);
    repo.upsert(&NestedEvidenceLineage {
        parent_data_source_id: DataSourceId("parent".into()),
        nested_file_path: "child.vhd".into(),
        parent_file_id: Some("file-1".into()),
        derived_data_source_id: Some(DataSourceId("derived".into())),
        offset: 0,
        length: 4096,
        probe_kind: "vhd-fixed-range".into(),
    })
    .unwrap();
    let rows = repo.find_for_case("case").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].derived_data_source_id, "derived");
    assert_eq!(rows[0].parent_file_id.as_deref(), Some("file-1"));
}

#[test]
fn lineage_rejects_negative_and_empty_ranges_at_insertion() {
    let conn = parent_source();
    for (offset, length) in [(-1, 4096), (0, -1), (0, 0)] {
        let error = insert_nested_range(&conn, offset, length).unwrap_err();
        assert!(matches!(
            error,
            persistence_sqlite::DbError::Sqlite(ref cause)
                if cause.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
        ));
    }
    insert_nested_range(&conn, 0, 4096).unwrap();
}
