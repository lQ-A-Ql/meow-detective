use super::*;

fn other_case(connection: &(impl CaseWriteAccess + ?Sized)) {
    CaseRepo::new(connection)
        .create(&CaseMeta {
            id: CaseId("case-2".into()),
            name: "Other Notebook".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .unwrap();
}

#[test]
fn notebook_case_scope_rejects_foreign_updates_parents_threads_and_citations() {
    let (_directory, mut connection, mut reader) = setup_step_listing();
    other_case(&connection);
    let entry = create(
        &connection,
        "Original",
        NotebookEntryType::Finding,
        EntryStatus::Draft,
        None,
    );
    assert!(matches!(
        update_entry(
            &connection,
            "case-2",
            &entry.id,
            Some("foreign"),
            None,
            None,
            None
        ),
        Err(NotebookError::WrongCase)
    ));
    assert!(matches!(
        get_thread(&mut reader, "case-2", &entry.id, Some(100), None),
        Err(NotebookError::WrongCase)
    ));
    assert!(matches!(
        create_entry(
            &connection,
            "case-2",
            "examiner",
            &NotebookEntryType::Finding,
            "Foreign child",
            "",
            &[],
            &EntryStatus::Draft,
            Some(&entry.id)
        ),
        Err(NotebookError::WrongCase)
    ));
    assert!(matches!(
        add_citation(
            &mut connection,
            std::path::Path::new("."),
            "case-2",
            &entry.id,
            CitationTarget::NotebookEntry(entry.id.clone()),
            "Foreign citation",
            None
        ),
        Err(NotebookError::WrongCase)
    ));
    assert_eq!(
        NotebookRepo::new(&connection)
            .get_entry(&entry.id)
            .unwrap()
            .unwrap()
            .title,
        "Original"
    );
    assert_eq!(
        NotebookRepo::new(&connection)
            .count_active_entries_for_case("case-2")
            .unwrap(),
        0
    );
    assert_eq!(
        NotebookRepo::new(&connection)
            .count_citations_for_case("case-1")
            .unwrap(),
        0
    );
}

#[test]
fn notebook_cursor_cannot_continue_in_another_case() {
    let (_directory, connection, mut reader) = setup_step_listing();
    other_case(&connection);
    for title in ["First", "Second"] {
        create(
            &connection,
            title,
            NotebookEntryType::Finding,
            EntryStatus::Draft,
            None,
        );
    }
    let filters = NotebookEntryFilters {
        limit: Some(1),
        ..Default::default()
    };
    let page = list_entries(&mut reader, "case-1", &filters, None).unwrap();
    assert!(matches!(
        list_entries(&mut reader, "case-2", &filters, page.next_cursor.as_deref()),
        Err(NotebookError::StaleCursor)
    ));
}
