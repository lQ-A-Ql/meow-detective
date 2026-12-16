use super::*;
use crate::session::write_conn;

fn setup_db() -> crate::CaseWriteSession {
    let conn = crate::CaseWriteSession::open_in_memory().unwrap();
    write_conn(&conn)
        .execute_batch(
            "CREATE TABLE cases (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            number TEXT,
            examiner TEXT,
            notes TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE TABLE jobs (
            id TEXT PRIMARY KEY NOT NULL,
            case_id TEXT NOT NULL REFERENCES cases(id),
            kind TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'pending',
            progress INTEGER NOT NULL DEFAULT 0,
            detail TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            started_at TEXT,
            finished_at TEXT,
            current_partition TEXT DEFAULT NULL,
            completed_partitions INTEGER DEFAULT 0,
            total_partitions INTEGER DEFAULT 0,
            partition_progress INTEGER DEFAULT 0,
            warning_count INTEGER NOT NULL DEFAULT 0,
            skipped_count INTEGER NOT NULL DEFAULT 0,
            failed_count INTEGER NOT NULL DEFAULT 0,
            partial INTEGER NOT NULL DEFAULT 0
        );",
        )
        .unwrap();
    write_conn(&conn).execute(
        "INSERT INTO cases (id, name, created_at, updated_at) VALUES (?1, ?2, datetime('now'), datetime('now'))",
        params!["case-1", "Test Case"],
    ).unwrap();
    conn
}

#[test]
fn create_returns_job_id() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);
    let id = repo.create("case-1", "ingest").unwrap();
    assert!(!id.0.is_empty());
}

#[test]
fn update_progress_changes_progress() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);
    let id = repo.create("case-1", "ingest").unwrap();

    repo.update_progress(&id, 50, "halfway").unwrap();

    let jobs = repo.list_recent(10).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].progress, 50);
    assert_eq!(jobs[0].detail, "halfway");
}

#[test]
fn find_by_id_returns_a_single_job_without_recent_list_limits() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);
    let first = repo.create("case-1", "first").unwrap();
    let second = repo.create("case-1", "second").unwrap();

    let found = repo.find_by_id(&first).unwrap().unwrap();

    assert_eq!(found.id, first);
    assert_eq!(found.kind, "first");
    assert_eq!(repo.find_by_id(&second).unwrap().unwrap().id, second);
    assert!(repo.find_by_id(&JobId("missing".into())).unwrap().is_none());
}

#[test]
fn active_kind_detail_prefix_prevents_duplicate_hash_jobs() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);
    let id = repo.create("case-1", "Evidence SHA-256").unwrap();
    repo.update_progress(&id, 1, "source=ds-1; queued").unwrap();

    assert!(repo
        .has_active_kind_with_detail_prefix("Evidence SHA-256", "source=ds-1; ")
        .unwrap());
    assert!(!repo
        .has_active_kind_with_detail_prefix("Evidence SHA-256", "source=ds-2; ")
        .unwrap());
    repo.complete(&id, "done").unwrap();
    assert!(!repo
        .has_active_kind_with_detail_prefix("Evidence SHA-256", "source=ds-1; ")
        .unwrap());
}

#[test]
fn complete_sets_status_to_completed() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);
    let id = repo.create("case-1", "ingest").unwrap();

    repo.complete(&id, "done").unwrap();

    let jobs = repo.list_recent(10).unwrap();
    assert_eq!(jobs[0].status, "completed");
    assert_eq!(jobs[0].progress, 100);
}

#[test]
fn fail_sets_status_to_failed() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);
    let id = repo.create("case-1", "ingest").unwrap();

    repo.fail(&id, "error occurred").unwrap();

    let jobs = repo.list_recent(10).unwrap();
    assert_eq!(jobs[0].status, "failed");
    assert_eq!(jobs[0].detail, "error occurred");
}

#[test]
fn cancellation_methods_update_status_without_schema_changes() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);
    let id = repo.create("case-1", "ingest").unwrap();

    repo.mark_cancelling(&id, "Cancel requested").unwrap();
    let jobs = repo.list_recent(10).unwrap();
    assert_eq!(jobs[0].status, "cancelling");
    assert_eq!(jobs[0].detail, "Cancel requested");

    repo.cancel(&id, "Import cancelled by user").unwrap();
    let jobs = repo.list_recent(10).unwrap();
    assert_eq!(jobs[0].status, "cancelled");
    assert_eq!(jobs[0].detail, "Import cancelled by user");
}

#[test]
fn cancellation_does_not_regress_terminal_jobs() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);
    let completed = repo.create("case-1", "ingest").unwrap();
    repo.complete(&completed, "done").unwrap();

    assert!(!repo
        .mark_cancelling(&completed, "late cancellation")
        .unwrap());
    assert!(!repo.cancel(&completed, "late cancellation").unwrap());

    let jobs = repo.list_recent(10).unwrap();
    assert_eq!(jobs[0].status, "completed");
    assert_eq!(jobs[0].detail, "done");
}

#[test]
fn list_recent_returns_jobs_ordered() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);

    let id1 = repo.create("case-1", "ingest").unwrap();
    let _id2 = repo.create("case-1", "search").unwrap();
    repo.complete(&id1, "done").unwrap();

    let jobs = repo.list_recent(10).unwrap();
    assert_eq!(jobs.len(), 2);
    // Running/pending jobs come before completed ones
    assert_eq!(jobs[0].status, "pending");
    assert_eq!(jobs[1].status, "completed");
}

#[test]
fn queued_job_stays_pending_until_admitted_and_cancelled_job_cannot_start() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);
    let job = repo.create("case-1", "test").unwrap();
    repo.update_progress(&job, 1, "queued").unwrap();
    assert_eq!(repo.list_recent(1).unwrap()[0].status, "pending");
    assert!(repo.start(&job).unwrap());
    assert!(!repo.start(&job).unwrap());
    assert_eq!(repo.list_recent(1).unwrap()[0].status, "running");
    assert!(repo.mark_cancelling(&job, "cancel").unwrap());
    assert!(!repo.start(&job).unwrap());
    assert!(repo.complete(&job, "not published").is_err());
    repo.complete_committed(&job, "published").unwrap();
    assert!(!repo.cancel(&job, "late cancellation").unwrap());
    assert!(repo.complete_committed(&job, "duplicate").is_err());
    repo.update_progress(&job, 3, "late progress").unwrap();
    repo.update_outcome_counts(&job, 9, 9, 9, true).unwrap();
    repo.update_partition_progress(&job, "late", 9, 9, 99)
        .unwrap();
    let stored = repo.list_recent(1).unwrap();
    assert_eq!(stored[0].status, "completed");
    assert_eq!(stored[0].progress, 100);
    assert_eq!(stored[0].detail, "published");
    assert_eq!(stored[0].warning_count, 0);
    assert_eq!(stored[0].total_partitions, 0);
}

#[test]
fn pending_jobs_are_recovered_after_restart() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);
    let pending = repo.create("case-1", "queued").unwrap();
    assert!(repo.find_interrupted().unwrap().contains(&pending));
}

#[test]
fn find_interrupted_returns_pending_running_and_cancelling() {
    let conn = setup_db();
    let repo = JobRepo::new(&conn);

    let running = repo.create("case-1", "import").unwrap();
    let cancelling = repo.create("case-1", "import").unwrap();
    repo.mark_cancelling(&cancelling, "test").unwrap();

    let completed = repo.create("case-1", "import").unwrap();
    repo.complete(&completed, "done").unwrap();

    let failed = repo.create("case-1", "import").unwrap();
    repo.fail(&failed, "err").unwrap();

    let interrupted = repo.find_interrupted().unwrap();
    let ids: Vec<&str> = interrupted.iter().map(|id| id.0.as_str()).collect();
    assert_eq!(interrupted.len(), 2);
    assert!(ids.contains(&running.0.as_str()));
    assert!(ids.contains(&cancelling.0.as_str()));
}
