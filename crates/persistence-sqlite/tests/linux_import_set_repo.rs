use persistence_sqlite::{
    open_in_memory,
    repositories::linux_import_set_repo::{
        LinuxImportSetMemberRecord, LinuxImportSetRecord, LinuxImportSetRepo,
    },
    runner,
};

#[test]
fn member_readiness_tracks_source_import_terminal_state() {
    let conn = open_in_memory().unwrap();
    runner::run_all(&conn).unwrap();
    conn.execute(
        "INSERT INTO cases (id, name) VALUES ('case-set', 'set')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO data_sources (id, case_id, name, kind, source_path, imported_at)
         VALUES ('source-1', 'case-set', 'node', 'e01', 'node.E01', datetime('now'))",
        [],
    )
    .unwrap();
    let repo = LinuxImportSetRepo::new(&conn);
    repo.insert(&LinuxImportSetRecord {
        id: "set-1".to_string(),
        case_id: "case-set".to_string(),
        name: "set".to_string(),
        root_path: "root".to_string(),
        import_state: "importing".to_string(),
        member_count: 1,
        ready_count: 0,
        failed_count: 0,
        last_error: None,
    })
    .unwrap();
    repo.insert_member(&LinuxImportSetMemberRecord {
        import_set_id: "set-1".to_string(),
        member_index: 0,
        source_path: "node.E01".to_string(),
        source_kind: "e01".to_string(),
        data_source_id: None,
        import_state: "pending".to_string(),
        last_error: None,
    })
    .unwrap();
    let member = domain::structure::StructureImportSetMember {
        id: "set-1".into(),
        index: 0,
        count: 1,
    };
    repo.bind_member_source("case-set", &member, "source-1")
        .unwrap();
    assert_eq!(
        repo.find_member_source_id("case-set", "set-1", 0)
            .unwrap()
            .as_deref(),
        Some("source-1")
    );
    repo.update_member_state_by_source("source-1", "ready_metadata", None)
        .unwrap();
    repo.bind_member_source("case-set", &member, "source-1")
        .unwrap();
    let member = repo.find_members("set-1").unwrap().pop().unwrap();
    assert_eq!(member.import_state, "ready_metadata");
}

#[test]
fn member_binding_rejects_another_case_source_path_kind_count_and_replacement() {
    let connection = open_in_memory().unwrap();
    runner::run_all(&connection).unwrap();
    connection
        .execute_batch(
            "INSERT INTO cases(id,name) VALUES('case-a','A'),('case-b','B');
             INSERT INTO data_sources(id,case_id,name,kind,source_path) VALUES
                ('selected','case-a','selected','raw','selected.raw'),
                ('replacement','case-a','replacement','raw','selected.raw'),
                ('other-path','case-a','other-path','raw','other.raw'),
                ('other-kind','case-a','other-kind','e01','selected.raw'),
                ('other-case','case-b','other-case','raw','selected.raw');",
        )
        .unwrap();
    let repository = LinuxImportSetRepo::new(&connection);
    repository
        .insert(&LinuxImportSetRecord {
            id: "set-a".into(),
            case_id: "case-a".into(),
            name: "Actual member binding".into(),
            root_path: ".".into(),
            import_state: "pending".into(),
            member_count: 1,
            ready_count: 0,
            failed_count: 0,
            last_error: None,
        })
        .unwrap();
    repository
        .insert_member(&LinuxImportSetMemberRecord {
            import_set_id: "set-a".into(),
            member_index: 0,
            source_path: "selected.raw".into(),
            source_kind: "raw".into(),
            data_source_id: None,
            import_state: "pending".into(),
            last_error: None,
        })
        .unwrap();
    let member = domain::structure::StructureImportSetMember {
        id: "set-a".into(),
        index: 0,
        count: 1,
    };
    for source in ["other-path", "other-kind", "other-case"] {
        assert!(repository
            .bind_member_source("case-a", &member, source)
            .is_err());
    }
    assert!(repository
        .bind_member_source("case-b", &member, "selected")
        .is_err());
    let wrong_count = domain::structure::StructureImportSetMember {
        count: 2,
        ..member.clone()
    };
    assert!(repository
        .bind_member_source("case-a", &wrong_count, "selected")
        .is_err());
    assert!(repository
        .find_member_source_id("case-a", "set-a", 0)
        .unwrap()
        .is_none());
    repository
        .bind_member_source("case-a", &member, "selected")
        .unwrap();
    assert!(repository
        .bind_member_source("case-a", &member, "replacement")
        .is_err());
    assert_eq!(
        repository
            .find_member_source_id("case-a", "set-a", 0)
            .unwrap()
            .as_deref(),
        Some("selected")
    );
}
