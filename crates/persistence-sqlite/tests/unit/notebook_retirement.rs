use super::{run_migrations, MIGRATIONS};
use rusqlite::Connection;

#[test]
fn retire_only_derived_cursor_state() {
    let conn = Connection::open_in_memory().unwrap();
    let (last, before) = MIGRATIONS.split_last().unwrap();
    assert_eq!(last.0, "0102_retire_notebook_query_state");
    run_migrations(&conn, before).unwrap();
    conn.execute_batch(
        "INSERT INTO cases(id,name) VALUES('case','case');
         INSERT INTO notebook_entries(id,case_id,author,entry_type,title,created_at,updated_at)
             VALUES('note','case','examiner','finding','saved evidence','now','now');
         INSERT INTO evidence_citations(id,entry_id,target_kind,target_json,display_label,cited_at)
             VALUES('cite','note','entity','{}','saved citation','now');
         INSERT INTO investigation_steps(id,case_id,step_kind,timestamp)
             VALUES('before','case','search','2026-12-17T00:00:00Z');",
    )
    .unwrap();

    assert_eq!(run_migrations(&conn, MIGRATIONS).unwrap(), 1);
    conn.execute_batch(
        "INSERT INTO cases(id,name) VALUES('new','new');
         INSERT INTO investigation_steps(id,case_id,step_kind,timestamp)
             VALUES('after','case','search','2026-12-17T00:00:01Z');",
    )
    .unwrap();
    let counts = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM notebook_entries),
                    (SELECT COUNT(*) FROM evidence_citations),
                    (SELECT COUNT(*) FROM investigation_steps),
                    (SELECT COUNT(*) FROM sqlite_master WHERE name = 'notebook_query_revisions')",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(counts, (1, 1, 2, 0));
}
