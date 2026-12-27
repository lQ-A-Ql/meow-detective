use crate::migrations::runner;
use rusqlite::Connection;

#[test]
fn source_database_upgrade_installs_graph_ordering_index() {
    let conn = Connection::open_in_memory().expect("open source database");
    let index = runner::SOURCE_MIGRATIONS
        .iter()
        .position(|m| m.0 == "source_004_graph_node_order_index")
        .unwrap();
    runner::run_source_migrations(&conn, &runner::SOURCE_MIGRATIONS[..index]).unwrap();
    assert_eq!(
        runner::run_source_migrations(&conn, &runner::SOURCE_MIGRATIONS[..=index]).unwrap(),
        1
    );
    assert_index_exists(&conn, "idx_source_graph_nodes_case_created_id");
}

fn assert_index_exists(conn: &Connection, index: &str) {
    let count: u32 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
            [index],
            |row| row.get(0),
        )
        .expect("query graph ordering index");
    assert_eq!(count, 1, "missing graph ordering index {index}");
}
