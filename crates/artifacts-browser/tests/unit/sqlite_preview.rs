use super::open_sqlite_in_memory;
use rusqlite::Connection;

#[test]
fn sqlite_preview_opens_a_read_only_copy_without_modifying_input() {
    let mut source = Connection::open_in_memory().expect("open fixture");
    source
        .execute_batch(
            "CREATE TABLE evidence(value TEXT); INSERT INTO evidence VALUES('original');",
        )
        .expect("seed fixture");
    let bytes = source
        .serialize("main")
        .expect("serialize fixture")
        .to_vec();
    let original = bytes.clone();

    let preview = open_sqlite_in_memory(&bytes).expect("open read-only copy");

    assert!(preview.execute("DELETE FROM evidence", []).is_err());
    let value: String = preview
        .query_row("SELECT value FROM evidence", [], |row| row.get(0))
        .expect("unchanged preview row");
    assert_eq!(value, "original");
    assert_eq!(bytes, original);
    let source_value: String = source
        .query_row("SELECT value FROM evidence", [], |row| row.get(0))
        .expect("unchanged source row");
    assert_eq!(source_value, "original");
}
