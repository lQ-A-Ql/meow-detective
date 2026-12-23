use super::{run_migrations, MIGRATIONS};
use rusqlite::Connection;

#[test]
fn retired_case_tables_disappear_without_losing_batch_status() {
    let old = Connection::open_in_memory().unwrap();
    old.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    run_migrations(&old, &MIGRATIONS[..MIGRATIONS.len() - 1]).unwrap();
    old.execute_batch(
        "INSERT INTO cases(id,name) VALUES('case','case');
         INSERT INTO batch_jobs(id,case_id,status) VALUES('batch','case','queued');
         INSERT INTO correlation_snapshots(case_id,snapshot_json,generated_at,artifact_hash)
             VALUES('case','{}','now','hash');",
    )
    .unwrap();
    assert_eq!(run_migrations(&old, MIGRATIONS).unwrap(), 1);
    let status: String = old
        .query_row(
            "SELECT status FROM batch_jobs WHERE id='batch'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "queued");
    let fresh = Connection::open_in_memory().unwrap();
    super::run_new_case(&fresh).unwrap();
    for connection in [&old, &fresh] {
        let remaining: i64 = connection.query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE type='table' AND name IN
             ('correlation_edges_cache','correlation_snapshots','batch_phases','batch_checkpoints')",
            [], |row| row.get(0),
        ).unwrap();
        assert_eq!(remaining, 0);
        let foreign_key_errors: i64 = connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(foreign_key_errors, 0);
    }
}
