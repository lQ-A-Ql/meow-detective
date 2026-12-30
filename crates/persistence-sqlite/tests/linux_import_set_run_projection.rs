use persistence_sqlite::{
    repositories::{LinuxImportSetMemberRecord, LinuxImportSetRecord, LinuxImportSetRepo},
    test_fixtures::{
        delete_projection_import_set, delete_source_record, foreign_key_violation_count,
        insert_case, insert_source, run_remaining_case_migrations,
    },
    CaseWriteSession,
};

#[test]
fn deleting_a_source_preserves_its_batch_member_until_the_batch_is_deleted() {
    let connection = batch();
    insert_source(&connection, "case", "source", "Disk", "raw", "disk.raw").unwrap();
    let repository = LinuxImportSetRepo::new(&connection);
    let mut member = LinuxImportSetMemberRecord {
        import_set_id: "set".into(),
        member_index: 0,
        source_path: "disk.raw".into(),
        source_kind: "raw".into(),
        data_source_id: Some("source".into()),
        import_state: "ready_metadata".into(),
        last_error: None,
    };
    repository.insert_member(&member).unwrap();
    assert_eq!(foreign_key_violation_count(&connection).unwrap(), 0);
    delete_source_record(&connection, "source").unwrap();
    member.data_source_id = None;
    assert_eq!(repository.find_members("set").unwrap(), [member]);
    delete_projection_import_set(&connection).unwrap();
    assert!(repository.find_members("set").unwrap().is_empty());
}

fn batch() -> CaseWriteSession {
    let connection = CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    insert_case(&connection, "case", "Projection").unwrap();
    LinuxImportSetRepo::new(&connection)
        .insert(&LinuxImportSetRecord {
            id: "set".into(),
            case_id: "case".into(),
            name: "Evidence set".into(),
            root_path: "registered-set".into(),
            import_state: "pending".into(),
            member_count: 1,
            ready_count: 0,
            failed_count: 0,
            last_error: None,
        })
        .unwrap();
    connection
}

#[test]
fn production_migrations_accept_partial_and_interrupted_without_unknown_states() {
    let connection = batch();
    let repository = LinuxImportSetRepo::new(&connection);
    for state in ["partial", "interrupted", "ready", "cancelled"] {
        repository.update_state("set", state, 0, 0, None).unwrap();
    }
    assert!(repository
        .update_state("set", "unknown", 0, 0, None)
        .is_err());
    assert_eq!(run_remaining_case_migrations(&connection).unwrap(), 0);
}
