use domain::{DataSourceId, NestedEvidenceLineage};
use persistence_sqlite::{
    repositories::nested_evidence_repo::NestedEvidenceRepo,
    test_fixtures::{
        insert_case, insert_source,
        structure::legacy::{
            install_legacy_lineage_roundtrip_schema, install_unchecked_nested_lineage_schema,
            negative_nested_range_conversion_column, prepare_nested_copy_source_migration,
            run_remaining_case_migrations, seed_negative_nested_range,
        },
    },
    CaseWriteSession,
};

#[test]
fn nested_range_migration_removes_copy_sources_and_keeps_unrelated_raw_evidence() {
    let conn = CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    prepare_nested_copy_source_migration(&conn).unwrap();
    assert_eq!(run_remaining_case_migrations(&conn).unwrap(), 1);
    let mut sources = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&conn)
        .find_by_case(&domain::CaseId("case".into()))
        .unwrap()
        .into_iter()
        .map(|source| source.id.0)
        .collect::<Vec<_>>();
    sources.sort();
    assert_eq!(sources, ["parent", "unrelated"]);
    assert!(NestedEvidenceRepo::new(&conn)
        .find_by_parent(&DataSourceId("parent".into()))
        .unwrap()
        .is_empty());
}

#[test]
fn lineage_round_trips_proved_range() {
    let conn = CaseWriteSession::open_in_memory().unwrap();
    install_legacy_lineage_roundtrip_schema(&conn).unwrap();
    let value = NestedEvidenceLineage {
        parent_data_source_id: DataSourceId("parent".into()),
        nested_file_path: "disk.vhd".into(),
        parent_file_id: Some("file-1".into()),
        derived_data_source_id: None,
        offset: 0,
        length: 4096,
        probe_kind: "vhd-fixed".into(),
    };
    let repo = NestedEvidenceRepo::new(&conn);
    repo.upsert(&value).unwrap();
    let rows = repo.find_by_parent(&value.parent_data_source_id).unwrap();
    assert_eq!(rows, vec![value]);
}

#[test]
fn lineage_finds_derivations_for_one_case_with_parent_metadata() {
    let conn = CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    insert_case(&conn, "case", "Case").unwrap();
    insert_source(&conn, "case", "parent", "Parent VHD", "raw", "parent.raw").unwrap();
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
fn lineage_rejects_negative_ranges_in_legacy_schema() {
    let conn = CaseWriteSession::open_in_memory().unwrap();
    install_unchecked_nested_lineage_schema(&conn).unwrap();
    for (offset, length, column) in [(-1, 4096, 4), (0, -1, 5)] {
        seed_negative_nested_range(&conn, offset, length).unwrap();
        let error = NestedEvidenceRepo::new(&conn)
            .find_by_parent(&DataSourceId("parent".into()))
            .unwrap_err();
        assert_eq!(
            negative_nested_range_conversion_column(&error),
            Some(column)
        );
    }
}
