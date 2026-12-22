use crate::migrations::runner::{run_migrations, MIGRATIONS};
use rusqlite::Connection;

#[test]
fn migration_removes_kind_dispatch_temp_tree_without_changing_binding_predicates() {
    let conn = crate::connection::open_in_memory().unwrap();
    let index = MIGRATIONS
        .iter()
        .position(|(name, _)| *name == "0106_lineage_reference_scalar_kind")
        .unwrap();
    run_migrations(&conn, &MIGRATIONS[..index]).unwrap();
    let before = trigger_sql(&conn);
    assert!(binding_temp_trees(&conn) > 0);

    run_migrations(&conn, MIGRATIONS).unwrap();
    let expected = before
        .replace(
            "NEW.kind IN ('source_revision','observation')",
            "(NEW.kind='source_revision' OR NEW.kind='observation')",
        )
        .replace(
            "NEW.kind IN ('file','artifact','timeline','finding','report','target')",
            "(NEW.kind='file' OR NEW.kind='artifact' OR NEW.kind='timeline' OR NEW.kind='finding' OR NEW.kind='report' OR NEW.kind='target')",
        );
    assert_eq!(
        trigger_sql(&conn).split_whitespace().collect::<Vec<_>>(),
        expected.split_whitespace().collect::<Vec<_>>()
    );
    assert_eq!(binding_temp_trees(&conn), 0);
}

fn trigger_sql(conn: &Connection) -> String {
    conn.query_row(
        "SELECT sql FROM sqlite_schema WHERE name='lineage_reference_insert_binding'",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

fn binding_temp_trees(conn: &Connection) -> usize {
    let mut statement = conn
        .prepare("EXPLAIN INSERT INTO lineage_evidence_refs VALUES ('c','id','file','{}')")
        .unwrap();
    let mut rows = statement.query([]).unwrap();
    let mut within_binding = false;
    let mut count = 0;
    while let Some(row) = rows.next().unwrap() {
        let address: i64 = row.get(0).unwrap();
        let opcode: String = row.get(1).unwrap();
        if address == 0 {
            let label: Option<String> = row.get(5).unwrap();
            within_binding = label
                .as_deref()
                .is_some_and(|label| label.ends_with("TRIGGER lineage_reference_insert_binding"));
        }
        count += usize::from(within_binding && opcode == "OpenEphemeral");
    }
    count
}
