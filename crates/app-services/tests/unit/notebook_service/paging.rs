use super::*;

fn entries(connection: &(impl CaseWriteAccess + ?Sized)) {
    for id in ["entry-a", "entry-b", "entry-c"] {
        NotebookRepo::new(connection)
            .create_entry(&domain::NotebookEntry {
                id: id.into(),
                case_id: "case-1".into(),
                parent_id: None,
                author: "examiner".into(),
                entry_type: NotebookEntryType::Finding,
                title: id.into(),
                body_markdown: String::new(),
                tags: vec![],
                status: EntryStatus::Draft,
                created_at: "2026-12-07T12:00:00Z".into(),
                updated_at: "2026-12-07T12:00:00Z".into(),
            })
            .unwrap();
    }
}

#[test]
fn stable_notebook_pages_order_equal_timestamps_by_entry_identity() {
    let (_directory, connection, mut reader) = setup_step_listing();
    entries(&connection);
    let filters = NotebookEntryFilters {
        limit: Some(1),
        ..Default::default()
    };
    let first = list_entries(&mut reader, "case-1", &filters, None).unwrap();
    assert_eq!(first.items[0].id, "entry-c");
    let second = list_entries(
        &mut reader,
        "case-1",
        &filters,
        first.next_cursor.as_deref(),
    )
    .unwrap();
    assert_eq!(second.items[0].id, "entry-b");
    let third = list_entries(
        &mut reader,
        "case-1",
        &filters,
        second.next_cursor.as_deref(),
    )
    .unwrap();
    assert_eq!(third.items[0].id, "entry-a");
    assert!(third.next_cursor.is_none());
}

#[test]
fn notebook_pages_reject_updated_results_and_changed_filters() {
    let (_directory, connection, mut reader) = setup_step_listing();
    entries(&connection);
    let filters = NotebookEntryFilters {
        limit: Some(1),
        ..Default::default()
    };
    let page = list_entries(&mut reader, "case-1", &filters, None).unwrap();
    let different = NotebookEntryFilters {
        search: Some("different".into()),
        ..filters.clone()
    };
    assert!(matches!(
        list_entries(
            &mut reader,
            "case-1",
            &different,
            page.next_cursor.as_deref()
        ),
        Err(NotebookError::StaleCursor)
    ));
    update_entry(
        &connection,
        "case-1",
        "entry-a",
        Some("changed"),
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        NotebookRepo::new(&connection)
            .count_active_entries_for_case("case-1")
            .unwrap(),
        3
    );
    assert!(matches!(
        list_entries(&mut reader, "case-1", &filters, page.next_cursor.as_deref()),
        Err(NotebookError::StaleCursor)
    ));
}

#[test]
fn notebook_page_limits_are_rejected_for_entries_and_steps() {
    let (_directory, _connection, mut reader) = setup_step_listing();
    for limit in [0, 501, u32::MAX] {
        let entries = NotebookEntryFilters {
            limit: Some(limit),
            ..Default::default()
        };
        let steps = StepFilters {
            limit: Some(limit),
            ..Default::default()
        };
        assert!(matches!(
            list_entries(&mut reader, "case-1", &entries, None),
            Err(NotebookError::Invalid(_))
        ));
        assert!(matches!(
            list_steps(&mut reader, "case-1", &steps, None),
            Err(NotebookError::Invalid(_))
        ));
        assert!(matches!(
            get_thread(&mut reader, "case-1", "entry", Some(limit), None),
            Err(NotebookError::Invalid(_))
        ));
    }
}

#[test]
fn thread_pages_keep_parent_order_and_stable_equal_timestamp_keys() {
    let (_directory, connection, mut reader) = setup_step_listing();
    for (id, parent) in [
        ("root", None),
        ("reply-a", Some("root")),
        ("reply-b", Some("root")),
        ("leaf", Some("reply-a")),
        ("unrelated", None),
    ] {
        NotebookRepo::new(&connection)
            .create_entry(&domain::NotebookEntry {
                id: id.into(),
                case_id: "case-1".into(),
                parent_id: parent.map(str::to_owned),
                author: "examiner".into(),
                entry_type: NotebookEntryType::Finding,
                title: id.into(),
                body_markdown: String::new(),
                tags: vec![],
                status: EntryStatus::Draft,
                created_at: "2026-12-07T12:00:00Z".into(),
                updated_at: "2026-12-07T12:00:00Z".into(),
            })
            .unwrap();
    }
    let mut page = get_thread(&mut reader, "case-1", "leaf", Some(1), None).unwrap();
    let mut ids = Vec::new();
    loop {
        assert!(page.items.len() <= 1);
        ids.extend(page.items.into_iter().map(|entry| entry.id));
        let Some(cursor) = page.next_cursor else {
            break;
        };
        page = get_thread(&mut reader, "case-1", "leaf", Some(1), Some(&cursor)).unwrap();
    }
    assert_eq!(ids, ["root", "reply-a", "reply-b", "leaf"]);
    let first = get_thread(&mut reader, "case-1", "root", Some(1), None).unwrap();
    assert!(matches!(
        get_thread(
            &mut reader,
            "case-1",
            "unrelated",
            Some(1),
            first.next_cursor.as_deref()
        ),
        Err(NotebookError::StaleCursor)
    ));
    update_entry(
        &connection,
        "case-1",
        "reply-a",
        Some("changed"),
        None,
        None,
        None,
    )
    .unwrap();
    assert!(matches!(
        get_thread(
            &mut reader,
            "case-1",
            "root",
            Some(1),
            first.next_cursor.as_deref()
        ),
        Err(NotebookError::StaleCursor)
    ));
}

#[test]
fn thread_response_is_bounded_at_the_maximum_page_size() {
    let (_directory, connection, mut reader) = setup_step_listing();
    for index in 0..503 {
        NotebookRepo::new(&connection)
            .create_entry(&domain::NotebookEntry {
                id: format!("entry-{index:04}"),
                case_id: "case-1".into(),
                parent_id: (index != 0).then(|| "entry-0000".into()),
                author: "examiner".into(),
                entry_type: NotebookEntryType::Finding,
                title: "Thread item".into(),
                body_markdown: String::new(),
                tags: vec![],
                status: EntryStatus::Draft,
                created_at: "2026-12-07T12:00:00Z".into(),
                updated_at: "2026-12-07T12:00:00Z".into(),
            })
            .unwrap();
    }
    let first = get_thread(&mut reader, "case-1", "entry-0000", Some(500), None).unwrap();
    assert_eq!(first.items.len(), 500);
    assert_eq!(first.items[0].id, "entry-0000");
    assert_eq!(first.items[499].id, "entry-0499");
    let second = get_thread(
        &mut reader,
        "case-1",
        "entry-0000",
        Some(500),
        first.next_cursor.as_deref(),
    )
    .unwrap();
    assert_eq!(second.items.len(), 3);
    assert_eq!(second.items[0].id, "entry-0500");
    assert!(second.next_cursor.is_none());
}

#[test]
fn step_pages_have_stable_keys_and_reject_new_records() {
    let (_directory, connection, mut reader) = setup_step_listing();
    for id in ["step-a", "step-b"] {
        NotebookRepo::new(&connection)
            .record_step(
                &persistence_sqlite::repositories::notebook_repo::InvestigationStep {
                    id: id.into(),
                    case_id: "case-1".into(),
                    step_kind: "search".into(),
                    params_json: "{}".into(),
                    timestamp: "2026-12-07T12:00:00Z".into(),
                    duration_ms: None,
                    case_state_hash: None,
                    success: None,
                    error_code: None,
                },
            )
            .unwrap();
    }
    let filters = StepFilters {
        limit: Some(1),
        ..Default::default()
    };
    let first = list_steps(&mut reader, "case-1", &filters, None).unwrap();
    assert_eq!(first.items[0].id, "step-b");
    let second = list_steps(
        &mut reader,
        "case-1",
        &filters,
        first.next_cursor.as_deref(),
    )
    .unwrap();
    assert_eq!(second.items[0].id, "step-a");
    assert!(second.next_cursor.is_none());
    record_step(
        &connection,
        "case-1",
        "search",
        "{}",
        "2026-12-07T13:00:00Z",
        1,
        true,
        None,
        None,
    )
    .unwrap();
    assert!(matches!(
        list_steps(
            &mut reader,
            "case-1",
            &filters,
            first.next_cursor.as_deref()
        ),
        Err(NotebookError::StaleCursor)
    ));
}
