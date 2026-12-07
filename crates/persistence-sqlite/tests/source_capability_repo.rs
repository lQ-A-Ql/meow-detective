use persistence_sqlite::{
    open_in_memory,
    repositories::source_capability_repo::{SourceCapabilityRepo, SourceCapabilityRow},
    runner,
};

const CASE_ID: &str = "case-capability";
const OTHER_CASE_ID: &str = "case-other";
const SOURCE_ID: &str = "source-capability";
const OTHER_SOURCE_ID: &str = "source-other";

fn row(
    case_id: &str,
    source_id: &str,
    capability: &str,
    state: &str,
    derived: i64,
) -> SourceCapabilityRow {
    SourceCapabilityRow {
        case_id: case_id.to_string(),
        data_source_id: source_id.to_string(),
        capability: capability.to_string(),
        state: state.to_string(),
        revision: 0,
        progress_done: 0,
        progress_total: None,
        phase: None,
        detail: None,
        error_code: None,
        derived,
        result_source_revision: None,
        result_attempt_id: None,
        result_owner_id: None,
        result_receipt_id: None,
        result_sha256: None,
        result_generation_name: None,
        updated_at: "2026-11-19T00:00:00Z".to_string(),
    }
}

fn setup_case_db() -> rusqlite::Connection {
    let conn = open_in_memory().expect("open case database");
    runner::run_all(&conn).expect("run case migrations");
    conn.execute(
        "INSERT INTO cases (id, name) VALUES (?1, 'Capability case'), (?2, 'Other case')",
        [CASE_ID, OTHER_CASE_ID],
    )
    .expect("insert cases");
    conn.execute(
        "INSERT INTO data_sources (id, case_id, name, kind, source_path)
         VALUES (?1, ?2, 'Capability source', 'e01', ''),
                (?3, ?4, 'Other source', 'e01', '')",
        [SOURCE_ID, CASE_ID, OTHER_SOURCE_ID, OTHER_CASE_ID],
    )
    .expect("insert sources");
    conn
}

#[test]
fn latest_migration_registers_source_capability_table() {
    let conn = setup_case_db();
    assert_eq!(
        runner::current_version(&conn).unwrap().as_deref(),
        Some(runner::latest_version())
    );
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='source_capability'")
        .expect("prepare table query")
        .query_map([], |row| row.get(0))
        .expect("query tables")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect tables");
    assert_eq!(tables, vec!["source_capability".to_string()]);
}

#[test]
fn upsert_inserts_and_updates_conflicting_key() {
    let conn = setup_case_db();
    let repo = SourceCapabilityRepo::new(&conn);

    repo.upsert(&row(CASE_ID, SOURCE_ID, "catalog", "pending", 1))
        .expect("insert catalog row");
    let mut updated = row(CASE_ID, SOURCE_ID, "catalog", "ready", 0);
    updated.revision = 2;
    updated.detail = Some("task confirmed".to_string());
    repo.upsert(&updated).expect("upsert catalog row");

    let stored = repo
        .get(CASE_ID, SOURCE_ID, "catalog")
        .expect("get row")
        .expect("row exists");
    assert_eq!(stored.state, "ready");
    assert_eq!(stored.revision, 2);
    assert_eq!(stored.detail.as_deref(), Some("task confirmed"));
    assert_eq!(stored.derived, 0);

    let list = repo.list_for_case(CASE_ID).expect("list case rows");
    assert_eq!(list.len(), 1);
    let other = repo
        .list_for_case(OTHER_CASE_ID)
        .expect("list other case rows");
    assert!(other.is_empty());
}

#[test]
fn insert_if_missing_never_overwrites_existing_row() {
    let conn = setup_case_db();
    let repo = SourceCapabilityRepo::new(&conn);

    repo.upsert(&row(CASE_ID, SOURCE_ID, "artifacts", "ready", 0))
        .expect("insert task-confirmed row");
    repo.insert_if_missing(&row(CASE_ID, SOURCE_ID, "artifacts", "pending", 1))
        .expect("attempt backfill insert");

    let stored = repo
        .get(CASE_ID, SOURCE_ID, "artifacts")
        .expect("get row")
        .expect("row exists");
    assert_eq!(stored.state, "ready");
    assert_eq!(stored.derived, 0);
}

#[test]
fn result_generation_is_persisted_and_queried_within_its_case_and_source() {
    let conn = setup_case_db();
    let repo = SourceCapabilityRepo::new(&conn);
    let mut first = row(CASE_ID, SOURCE_ID, "artifacts", "ready", 0);
    first.result_generation_name = Some("source.fjall.build.analysis-first".into());
    first.result_receipt_id = Some("receipt-first".into());
    repo.upsert(&first).unwrap();
    assert_eq!(
        repo.get(CASE_ID, SOURCE_ID, "artifacts").unwrap(),
        Some(first.clone())
    );
    assert_eq!(repo.list_for_case(CASE_ID).unwrap(), vec![first]);
    assert_eq!(
        repo.result_generations(CASE_ID, SOURCE_ID).unwrap(),
        vec!["source.fjall.build.analysis-first"]
    );
    assert!(repo
        .result_generations(OTHER_CASE_ID, SOURCE_ID)
        .unwrap()
        .is_empty());
    assert!(repo
        .result_generations(CASE_ID, OTHER_SOURCE_ID)
        .unwrap()
        .is_empty());
    let mut pending = row(CASE_ID, SOURCE_ID, "graph", "pending", 1);
    pending.result_generation_name = Some("source.fjall.build.analysis-derived".into());
    pending.result_receipt_id = Some("receipt-derived".into());
    repo.upsert(&pending).unwrap();
    assert_eq!(
        repo.result_generations(CASE_ID, SOURCE_ID).unwrap(),
        vec!["source.fjall.build.analysis-first"]
    );
}

#[test]
fn published_record_revision_stays_bound_to_the_same_receipt_and_generation() {
    let connection = setup_case_db();
    let repository = SourceCapabilityRepo::new(&connection);
    let mut published = row(CASE_ID, SOURCE_ID, "artifacts", "ready", 0);
    published.result_receipt_id = Some("receipt-one".into());
    published.result_generation_name = Some("source.fjall.build.one".into());
    published.result_sha256 = Some("a".repeat(64));
    repository.upsert(&published).unwrap();
    repository.bind_record_revision(&published, 42).unwrap();
    assert_eq!(
        repository.published_record_revision(&published).unwrap(),
        Some(42)
    );
    published.progress_done = 42;
    repository.upsert(&published).unwrap();
    assert_eq!(
        repository.published_record_revision(&published).unwrap(),
        Some(42)
    );
    published.result_generation_name = Some("source.fjall.build.two".into());
    repository.upsert(&published).unwrap();
    assert_eq!(
        repository.published_record_revision(&published).unwrap(),
        None
    );
    repository.bind_record_revision(&published, 0).unwrap();
    assert_eq!(
        repository.published_record_revision(&published).unwrap(),
        Some(0)
    );
    published.result_receipt_id = Some("receipt-two".into());
    assert!(repository.bind_record_revision(&published, 7).is_err());
}
