use crate::runner;
use rusqlite::Connection;

#[test]
fn case_database_upgrade_installs_graph_ordering_index() {
    let conn = Connection::open_in_memory().expect("open case database");
    let index = runner::MIGRATIONS
        .iter()
        .position(|m| m.0 == "0036_graph_node_order_index")
        .unwrap();
    runner::run_migrations(&conn, &runner::MIGRATIONS[..index]).unwrap();
    assert_eq!(
        runner::run_migrations(&conn, &runner::MIGRATIONS[..=index]).unwrap(),
        1
    );
    assert_index_exists(&conn, "idx_graph_nodes_case_created_id");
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
