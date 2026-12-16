use super::*;
use domain::notebook::CitationTarget;
use domain::{CaseId, CaseMeta, EntryStatus, NotebookEntryType};
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::NotebookEntryFilters;
use persistence_sqlite::repositories::NotebookRepo;
use persistence_sqlite::repositories::StepFilters;
use persistence_sqlite::{CaseReadSession, CaseWriteAccess, CaseWriteSession};

fn setup() -> CaseWriteSession {
    initialize(CaseWriteSession::open_in_memory().unwrap())
}

fn setup_step_listing() -> (tempfile::TempDir, CaseWriteSession, CaseReadSession) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("app.db");
    let connection = initialize(CaseWriteSession::open_or_create(&path).unwrap());
    let reader = CaseReadSession::open(&path).unwrap();
    (directory, connection, reader)
}

fn initialize(connection: CaseWriteSession) -> CaseWriteSession {
    connection.run_migrations().unwrap();
    CaseRepo::new(&connection)
        .create(&CaseMeta {
            id: CaseId("case-1".to_string()),
            name: "Notebook Test Case".to_string(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .unwrap();
    connection
}

fn create(
    connection: &(impl CaseWriteAccess + ?Sized),
    title: &str,
    entry_type: NotebookEntryType,
    status: EntryStatus,
    parent_id: Option<&str>,
) -> domain::NotebookEntry {
    create_entry(
        connection,
        "case-1",
        "investigator",
        &entry_type,
        title,
        "## Details\n\nFound `cmd.exe` with unexpected hash.",
        &["suspicious".into(), "cmd".into()],
        &status,
        parent_id,
    )
    .unwrap()
}

#[test]
fn create_and_retrieve_entry() {
    let connection = setup();
    let entry = create(
        &connection,
        "Suspicious file found",
        NotebookEntryType::Finding,
        EntryStatus::Draft,
        None,
    );
    assert_eq!(entry.case_id, "case-1");
    assert_eq!(entry.author, "investigator");
    assert_eq!(entry.entry_type, NotebookEntryType::Finding);
    assert_eq!(entry.title, "Suspicious file found");
    assert!(entry.body_markdown.contains("cmd.exe"));
    assert_eq!(entry.tags, ["suspicious", "cmd"]);
    assert_eq!(entry.status, EntryStatus::Draft);
    assert!(entry.parent_id.is_none());
    assert_eq!(
        NotebookRepo::new(&connection).get_entry(&entry.id).unwrap(),
        Some(entry)
    );
}

#[test]
fn create_entry_with_parent() {
    let connection = setup();
    let parent = create(
        &connection,
        "Parent",
        NotebookEntryType::Observation,
        EntryStatus::Draft,
        None,
    );
    let child = create(
        &connection,
        "Child",
        NotebookEntryType::Hypothesis,
        EntryStatus::Draft,
        Some(&parent.id),
    );
    assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));
}

#[test]
fn update_entry_fields() {
    let connection = setup();
    let entry = create(
        &connection,
        "Original title",
        NotebookEntryType::Observation,
        EntryStatus::Draft,
        None,
    );
    let updated = update_entry(
        &connection,
        "case-1",
        &entry.id,
        Some("Updated title"),
        Some("Updated body"),
        Some(&["tag-b".to_string()]),
        Some(&EntryStatus::Reviewed),
    )
    .unwrap();
    assert_eq!(updated.id, entry.id);
    assert_eq!(updated.title, "Updated title");
    assert_eq!(updated.body_markdown, "Updated body");
    assert_eq!(updated.tags, ["tag-b"]);
    assert_eq!(updated.status, EntryStatus::Reviewed);
}

#[test]
fn update_entry_preserves_absent_fields_and_clears_explicit_empty_fields() {
    let connection = setup();
    let entry = create(
        &connection,
        "Original title",
        NotebookEntryType::Observation,
        EntryStatus::Draft,
        None,
    );
    let updated = update_entry(
        &connection,
        "case-1",
        &entry.id,
        Some("New title"),
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(updated.body_markdown, entry.body_markdown);
    assert_eq!(updated.tags, entry.tags);
    assert_eq!(updated.status, entry.status);
    let cleared = update_entry(
        &connection,
        "case-1",
        &entry.id,
        None,
        Some(""),
        Some(&[]),
        None,
    )
    .unwrap();
    assert_eq!(cleared.title, "New title");
    assert!(cleared.body_markdown.is_empty());
    assert!(cleared.tags.is_empty());
}

#[test]
fn list_entries_with_filters() {
    let (_directory, connection, mut reader) = setup_step_listing();
    for (title, entry_type, status) in [
        (
            "Finding One",
            NotebookEntryType::Finding,
            EntryStatus::Draft,
        ),
        (
            "Observation ABC",
            NotebookEntryType::Observation,
            EntryStatus::Final,
        ),
        (
            "Conclusion XYZ",
            NotebookEntryType::Conclusion,
            EntryStatus::Draft,
        ),
    ] {
        create(&connection, title, entry_type, status, None);
    }
    assert_eq!(
        list_entries(
            &mut reader,
            "case-1",
            &NotebookEntryFilters::default(),
            None
        )
        .unwrap()
        .items
        .len(),
        3
    );
    let filtered = list_entries(
        &mut reader,
        "case-1",
        &NotebookEntryFilters {
            entry_type: Some(NotebookEntryType::Finding),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(filtered.items.len(), 1);
    assert_eq!(filtered.items[0].entry_type, NotebookEntryType::Finding);
    let filtered = list_entries(
        &mut reader,
        "case-1",
        &NotebookEntryFilters {
            status: Some(EntryStatus::Final),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(filtered.items.len(), 1);
    assert_eq!(filtered.items[0].status, EntryStatus::Final);
    let filtered = list_entries(
        &mut reader,
        "case-1",
        &NotebookEntryFilters {
            search: Some("XYZ".to_string()),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(filtered.items.len(), 1);
    assert_eq!(filtered.items[0].title, "Conclusion XYZ");
}

#[test]
fn get_thread_returns_full_parent_chain_and_replies() {
    let (_directory, connection, mut reader) = setup_step_listing();
    let root = create(
        &connection,
        "Root",
        NotebookEntryType::Observation,
        EntryStatus::Draft,
        None,
    );
    let child = create(
        &connection,
        "Child",
        NotebookEntryType::Hypothesis,
        EntryStatus::Draft,
        Some(&root.id),
    );
    let leaf = create(
        &connection,
        "Leaf",
        NotebookEntryType::Finding,
        EntryStatus::Draft,
        Some(&child.id),
    );
    for entry_id in [&leaf.id, &root.id] {
        let thread = get_thread(&mut reader, "case-1", entry_id, Some(100), None).unwrap();
        let ids = thread
            .items
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, [&root.id, &child.id, &leaf.id]);
    }
    assert!(get_thread(&mut reader, "case-1", "missing", Some(100), None).is_err());
}

#[test]
fn add_citation_and_retrieve() {
    let mut connection = setup();
    let entry = create(
        &connection,
        "Entry with citations",
        NotebookEntryType::Finding,
        EntryStatus::Draft,
        None,
    );
    let citation = add_citation(
        &mut connection,
        std::path::Path::new("."),
        "case-1",
        &entry.id,
        CitationTarget::NotebookEntry(entry.id.clone()),
        "cmd.exe hash mismatch",
        Some("SHA256: abcd1234"),
    )
    .unwrap();
    assert_eq!(
        citation.target,
        CitationTarget::NotebookEntry(entry.id.clone())
    );
    assert_eq!(citation.snippet.as_deref(), Some("SHA256: abcd1234"));
    assert_eq!(
        NotebookRepo::new(&connection)
            .list_citations_for_entry(&entry.id)
            .unwrap(),
        [citation]
    );
}

#[test]
fn record_and_list_steps() {
    let (_directory, connection, mut reader) = setup_step_listing();
    let success = record_step(
        &connection,
        "case-1",
        "import",
        r#"{"source":"disk.img"}"#,
        "2026-06-14T12:00:00Z",
        5000,
        true,
        None,
        Some("abc123hash"),
    )
    .unwrap();
    let failure = record_step(
        &connection,
        "case-1",
        "artifact_extract",
        r#"{"family":"LNK"}"#,
        "2026-06-14T12:02:00Z",
        0,
        false,
        Some("E_PARSE_FAILED"),
        None,
    )
    .unwrap();
    assert_eq!(success.duration_ms, Some(5000));
    assert_eq!(success.success, Some(true));
    assert_eq!(success.case_state_hash.as_deref(), Some("abc123hash"));
    assert_eq!(failure.success, Some(false));
    assert_eq!(failure.error_code.as_deref(), Some("E_PARSE_FAILED"));
    assert_eq!(
        list_steps(&mut reader, "case-1", &StepFilters::default(), None)
            .unwrap()
            .items
            .len(),
        2
    );
    let filtered = list_steps(
        &mut reader,
        "case-1",
        &StepFilters {
            step_kind: Some("import".into()),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(filtered.items.len(), 1);
    assert_eq!(filtered.items[0].id, success.id);
    let filtered = list_steps(
        &mut reader,
        "case-1",
        &StepFilters {
            success: Some(false),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(filtered.items.len(), 1);
    assert_eq!(filtered.items[0].id, failure.id);
}

mod case_scope;
mod paging;
