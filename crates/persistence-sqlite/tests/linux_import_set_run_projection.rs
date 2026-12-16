use persistence_sqlite::{
    repositories::linux_import_set_repo::{LinuxImportSetRecord, LinuxImportSetRepo},
    test_fixtures::{
        insert_case,
        structure::legacy::{
            apply_import_set_run_state_projection, delete_projection_import_set,
            delete_projection_registered_source, foreign_key_violation_count,
            import_set_projection_metadata, install_legacy_import_set_projection,
            run_remaining_case_migrations,
        },
    },
    CaseReadAccess, CaseWriteSession,
};

#[test]
fn upgrading_import_set_states_preserves_every_member_and_foreign_key() {
    let mut connection = CaseWriteSession::open_in_memory().unwrap();
    install_legacy_import_set_projection(&connection).unwrap();
    let before = members(&connection);
    apply_import_set_run_state_projection(&mut connection).unwrap();
    assert_eq!(members(&connection), before);
    assert_eq!(
        import_set_projection_metadata(&connection).unwrap(),
        ("failed".into(), 1, 1, "created".into(), "updated".into())
    );
    assert_eq!(foreign_key_violation_count(&connection).unwrap(), 0);
    delete_projection_registered_source(&connection).unwrap();
    assert_eq!(members(&connection)[0].1, None);
    delete_projection_import_set(&connection).unwrap();
    assert!(members(&connection).is_empty());
}

#[test]
fn production_migrations_accept_partial_and_interrupted_without_unknown_states() {
    let connection = CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    insert_case(&connection, "case", "Projection").unwrap();
    let repository = LinuxImportSetRepo::new(&connection);
    repository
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
    for state in ["partial", "interrupted", "ready", "cancelled"] {
        repository.update_state("set", state, 0, 0, None).unwrap();
    }
    assert!(repository
        .update_state("set", "unknown", 0, 0, None)
        .is_err());
    assert_eq!(run_remaining_case_migrations(&connection).unwrap(), 0);
}

fn members(
    connection: &(impl CaseReadAccess + ?Sized),
) -> Vec<(u32, Option<String>, String, Option<String>)> {
    LinuxImportSetRepo::new(connection)
        .find_members("set")
        .unwrap()
        .into_iter()
        .map(|member| {
            (
                member.member_index,
                member.data_source_id,
                member.import_state,
                member.last_error,
            )
        })
        .collect()
}
