use super::*;
use crate::session::write_conn;
use domain::notebook::CitationTarget;
use domain::NotebookEntryType;

#[test]
fn invalid_notebook_fields_return_storage_errors() {
    let connection = setup();
    let repository = NotebookRepo::new(&connection);
    let entry = make_entry(
        "invalid",
        "case-1",
        None,
        NotebookEntryType::Observation,
        "Entry",
        EntryStatus::Draft,
    );
    repository.create_entry(&entry).unwrap();
    for update in [
        "UPDATE notebook_entries SET tags='invalid-json' WHERE id='invalid'",
        "UPDATE notebook_entries SET tags='[]',entry_type='unknown' WHERE id='invalid'",
        "UPDATE notebook_entries SET entry_type='observation',status='unknown' WHERE id='invalid'",
    ] {
        write_conn(&connection).execute(update, []).unwrap();
        assert!(repository.get_entry("invalid").is_err());
    }
}

fn setup() -> crate::CaseWriteSession {
    let conn = crate::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    // Insert a dummy case for foreign key
    write_conn(&conn)
        .execute(
            "INSERT INTO cases (id, name, created_at, updated_at) VALUES ('case-1', 'Test', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    conn
}

fn make_entry(
    id: &str,
    case_id: &str,
    parent_id: Option<&str>,
    entry_type: NotebookEntryType,
    title: &str,
    status: EntryStatus,
) -> NotebookEntry {
    NotebookEntry {
        id: id.to_string(),
        case_id: case_id.to_string(),
        parent_id: parent_id.map(|s| s.to_string()),
        author: "tester".to_string(),
        entry_type,
        title: title.to_string(),
        body_markdown: format!("Body for {id}"),
        tags: vec!["test".to_string()],
        status,
        created_at: "2026-06-14T00:00:00Z".to_string(),
        updated_at: "2026-06-14T00:00:00Z".to_string(),
    }
}

fn make_citation(id: &str, entry_id: &str, target: CitationTarget) -> EvidenceCitation {
    EvidenceCitation {
        id: id.to_string(),
        entry_id: entry_id.to_string(),
        target,
        display_label: format!("cite-{id}"),
        snippet: Some("relevant snippet".to_string()),
        cited_at: "2026-06-14T00:00:00Z".to_string(),
    }
}

fn make_step(id: &str, case_id: &str, step_kind: &str) -> InvestigationStep {
    InvestigationStep {
        id: id.to_string(),
        case_id: case_id.to_string(),
        step_kind: step_kind.to_string(),
        params_json: r#"{"key":"value"}"#.to_string(),
        timestamp: "2026-06-14T00:00:00Z".to_string(),
        duration_ms: Some(1500),
        case_state_hash: None,
        success: Some(true),
        error_code: None,
    }
}

#[test]
fn create_and_get_entry() {
    let conn = setup();
    let repo = NotebookRepo::new(&conn);
    let entry = make_entry(
        "e1",
        "case-1",
        None,
        NotebookEntryType::Finding,
        "A Finding",
        EntryStatus::Draft,
    );
    repo.create_entry(&entry).unwrap();

    let fetched = repo.get_entry("e1").unwrap().expect("entry should exist");
    assert_eq!(fetched.id, "e1");
    assert_eq!(fetched.title, "A Finding");
    assert_eq!(fetched.entry_type, NotebookEntryType::Finding);
    assert_eq!(fetched.status, EntryStatus::Draft);
    assert_eq!(fetched.tags, vec!["test"]);
}

#[test]
fn update_entry_fields() {
    let conn = setup();
    let repo = NotebookRepo::new(&conn);
    let entry = make_entry(
        "e1",
        "case-1",
        None,
        NotebookEntryType::Observation,
        "Original",
        EntryStatus::Draft,
    );
    repo.create_entry(&entry).unwrap();

    repo.update_entry(
        "e1",
        Some("Updated Title"),
        Some("Updated body"),
        None,
        Some(&EntryStatus::Reviewed),
        "2026-06-14T01:00:00Z",
    )
    .unwrap();

    let fetched = repo.get_entry("e1").unwrap().unwrap();
    assert_eq!(fetched.title, "Updated Title");
    assert_eq!(fetched.body_markdown, "Updated body");
    assert_eq!(fetched.status, EntryStatus::Reviewed);
    assert_eq!(fetched.updated_at, "2026-06-14T01:00:00Z");
    // tags not updated
    assert_eq!(fetched.tags, vec!["test"]);
}

#[test]
fn list_entries_with_filters() {
    let conn = setup();
    let repo = NotebookRepo::new(&conn);
    let e1 = make_entry(
        "e1",
        "case-1",
        None,
        NotebookEntryType::Finding,
        "Finding One",
        EntryStatus::Draft,
    );
    let e2 = make_entry(
        "e2",
        "case-1",
        None,
        NotebookEntryType::Observation,
        "Observation Two",
        EntryStatus::Final,
    );
    let e3 = make_entry(
        "e3",
        "case-1",
        None,
        NotebookEntryType::Observation,
        "Observation Three",
        EntryStatus::Draft,
    );
    repo.create_entry(&e1).unwrap();
    repo.create_entry(&e2).unwrap();
    repo.create_entry(&e3).unwrap();

    // Filter by entry type
    let filters = NotebookEntryFilters {
        entry_type: Some(NotebookEntryType::Observation),
        ..Default::default()
    };
    let results = repo.list_entries("case-1", &filters).unwrap();
    assert_eq!(results.len(), 2);

    // Filter by status
    let filters = NotebookEntryFilters {
        status: Some(EntryStatus::Final),
        ..Default::default()
    };
    let results = repo.list_entries("case-1", &filters).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, "e2");

    // Search
    let filters = NotebookEntryFilters {
        search: Some("Three".to_string()),
        ..Default::default()
    };
    let results = repo.list_entries("case-1", &filters).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, "e3");
}

#[test]
fn get_thread_recursive_cte() {
    let conn = setup();
    let repo = NotebookRepo::new(&conn);
    let root = make_entry(
        "root",
        "case-1",
        None,
        NotebookEntryType::Observation,
        "Root",
        EntryStatus::Draft,
    );
    let child1 = make_entry(
        "child1",
        "case-1",
        Some("root"),
        NotebookEntryType::Hypothesis,
        "Child 1",
        EntryStatus::Draft,
    );
    let child2 = make_entry(
        "child2",
        "case-1",
        Some("child1"),
        NotebookEntryType::Finding,
        "Child 2",
        EntryStatus::Draft,
    );
    repo.create_entry(&root).unwrap();
    repo.create_entry(&child1).unwrap();
    repo.create_entry(&child2).unwrap();

    let thread = repo.get_thread_page("case-1", "root", None, 100).unwrap();
    assert_eq!(thread.len(), 3);
    assert_eq!(thread[0].0.id, "root");
    assert_eq!(thread[1].0.id, "child1");
    assert_eq!(thread[2].0.id, "child2");
}

#[test]
fn deleted_entry_is_absent_from_reads() {
    let conn = setup();
    let repo = NotebookRepo::new(&conn);
    let entry = make_entry(
        "e1",
        "case-1",
        None,
        NotebookEntryType::Observation,
        "To Delete",
        EntryStatus::Draft,
    );
    repo.create_entry(&entry).unwrap();

    write_conn(&conn)
        .execute(
            "UPDATE notebook_entries SET status='deleted' WHERE id='e1'",
            [],
        )
        .unwrap();
    assert!(repo.get_entry("e1").unwrap().is_none());
    assert!(repo
        .get_thread_page("case-1", "e1", None, 100)
        .unwrap()
        .is_empty());
    assert!(repo
        .list_entries("case-1", &NotebookEntryFilters::default())
        .unwrap()
        .is_empty());
}

#[test]
fn add_and_list_citations() {
    let conn = setup();
    let repo = NotebookRepo::new(&conn);
    let entry = make_entry(
        "e1",
        "case-1",
        None,
        NotebookEntryType::Finding,
        "With Citations",
        EntryStatus::Draft,
    );
    repo.create_entry(&entry).unwrap();

    let c1 = make_citation("c1", "e1", CitationTarget::NotebookEntry("e1".into()));
    let c2 = make_citation("c2", "e1", CitationTarget::NotebookEntry("e1".into()));
    repo.add_citation(&c1).unwrap();
    repo.add_citation(&c2).unwrap();

    let citations = repo.list_citations_for_entry("e1").unwrap();
    assert_eq!(citations.len(), 2);

    repo.remove_citation("c1").unwrap();
    let citations = repo.list_citations_for_entry("e1").unwrap();
    assert_eq!(citations.len(), 1);
    assert_eq!(citations[0].id, "c2");
}

#[test]
fn record_and_list_steps() {
    let conn = setup();
    let repo = NotebookRepo::new(&conn);
    let s1 = make_step("s1", "case-1", "import");
    let s2 = make_step("s2", "case-1", "search");
    repo.record_step(&s1).unwrap();
    repo.record_step(&s2).unwrap();

    let all = repo.list_steps("case-1", &StepFilters::default()).unwrap();
    assert_eq!(all.len(), 2);

    // Filter by step_kind
    let filters = StepFilters {
        step_kind: Some("import".to_string()),
        ..Default::default()
    };
    let filtered = repo.list_steps("case-1", &filters).unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].id, "s1");
    assert_eq!(filtered[0].success, Some(true));
}

#[test]
fn batch_citations_maps_correctly() {
    let conn = setup();
    let repo = NotebookRepo::new(&conn);
    let e1 = make_entry(
        "e1",
        "case-1",
        None,
        NotebookEntryType::Finding,
        "E1",
        EntryStatus::Draft,
    );
    let e2 = make_entry(
        "e2",
        "case-1",
        None,
        NotebookEntryType::Finding,
        "E2",
        EntryStatus::Draft,
    );
    repo.create_entry(&e1).unwrap();
    repo.create_entry(&e2).unwrap();

    let c1 = make_citation("c1", "e1", CitationTarget::NotebookEntry("e1".into()));
    let c2 = make_citation("c2", "e1", CitationTarget::NotebookEntry("e1".into()));
    let c3 = make_citation("c3", "e2", CitationTarget::NotebookEntry("e2".into()));
    repo.add_citation(&c1).unwrap();
    repo.add_citation(&c2).unwrap();
    repo.add_citation(&c3).unwrap();

    let map = repo
        .batch_citations_for_entries(&["e1".to_string(), "e2".to_string()])
        .unwrap();
    assert_eq!(map.len(), 2);
    assert_eq!(map.get("e1").map(|v| v.len()), Some(2));
    assert_eq!(map.get("e2").map(|v| v.len()), Some(1));
}

#[test]
fn get_nonexistent_entry_returns_none() {
    let conn = setup();
    let repo = NotebookRepo::new(&conn);
    let result = repo.get_entry("no-such").unwrap();
    assert!(result.is_none());
}

#[test]
fn thread_preserves_valid_descendants_of_deleted_entries() {
    let conn = setup();
    let repo = NotebookRepo::new(&conn);
    for (id, parent) in [
        ("root", None),
        ("middle", Some("root")),
        ("child", Some("middle")),
    ] {
        repo.create_entry(&make_entry(
            id,
            "case-1",
            parent,
            NotebookEntryType::Finding,
            id,
            EntryStatus::Draft,
        ))
        .unwrap();
    }
    write_conn(&conn)
        .execute(
            "UPDATE notebook_entries SET status='deleted' WHERE id IN ('root', 'middle')",
            [],
        )
        .unwrap();
    let thread = repo.get_thread_page("case-1", "child", None, 100).unwrap();
    assert_eq!(thread.len(), 1);
    assert_eq!(thread[0].0.id, "child");
    assert!(repo
        .get_thread_page("case-1", "middle", None, 100)
        .unwrap()
        .is_empty());
    assert_eq!(repo.count_active_entries_for_case("case-1").unwrap(), 1);
    assert_eq!(
        repo.list_entries("case-1", &NotebookEntryFilters::default())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn case_counts_exclude_deleted_entries_and_other_cases() {
    let conn = setup();
    let repo = NotebookRepo::new(&conn);
    write_conn(&conn).execute(
        "INSERT INTO cases (id, name, created_at, updated_at) VALUES ('case-2', 'Other', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();

    for entry in [
        make_entry(
            "active-1",
            "case-1",
            None,
            NotebookEntryType::Finding,
            "Active",
            EntryStatus::Draft,
        ),
        make_entry(
            "deleted-1",
            "case-1",
            None,
            NotebookEntryType::Observation,
            "Deleted",
            EntryStatus::Draft,
        ),
        make_entry(
            "other-1",
            "case-2",
            None,
            NotebookEntryType::Finding,
            "Other case",
            EntryStatus::Draft,
        ),
    ] {
        repo.create_entry(&entry).unwrap();
    }

    for citation in [
        make_citation(
            "active-citation",
            "active-1",
            CitationTarget::NotebookEntry("active-1".into()),
        ),
        make_citation(
            "deleted-citation",
            "deleted-1",
            CitationTarget::NotebookEntry("deleted-1".into()),
        ),
        make_citation(
            "other-citation",
            "other-1",
            CitationTarget::NotebookEntry("other-1".into()),
        ),
    ] {
        repo.add_citation(&citation).unwrap();
    }
    write_conn(&conn)
        .execute(
            "UPDATE notebook_entries SET status='deleted' WHERE id='deleted-1'",
            [],
        )
        .unwrap();

    assert_eq!(repo.count_active_entries_for_case("case-1").unwrap(), 1);
    assert_eq!(repo.count_citations_for_case("case-1").unwrap(), 1);
    assert_eq!(repo.count_active_entries_for_case("case-2").unwrap(), 1);
    assert_eq!(repo.count_citations_for_case("case-2").unwrap(), 1);
    assert_eq!(repo.count_active_entries_for_case("missing").unwrap(), 0);
    assert_eq!(repo.count_citations_for_case("missing").unwrap(), 0);
}
