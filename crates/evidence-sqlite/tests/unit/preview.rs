use super::{open_sqlite_in_memory, preview_sqlite_document, SqlitePreviewError};
use rusqlite::Connection;

fn database_bytes(sql: &str) -> Vec<u8> {
    let mut connection = Connection::open_in_memory().expect("open fixture");
    connection.execute_batch(sql).expect("seed fixture");
    let bytes = connection.serialize("main").expect("serialize fixture");
    bytes.to_vec()
}

#[test]
fn sqlite_preview_lists_sorted_tables_and_exact_rendered_values() {
    let bytes = database_bytes(
        "CREATE TABLE meta(key TEXT, value TEXT);
         INSERT INTO meta VALUES ('schema', '1');
         CREATE TABLE logins(id INTEGER PRIMARY KEY AUTOINCREMENT, url TEXT, username TEXT, note BLOB);
         INSERT INTO logins(url, username, note) VALUES
           ('http://3w.jlzb.vip/login', 'admin', X'0102'),
           ('https://example.com', 'alice', NULL);
         CREATE VIEW login_view AS SELECT * FROM logins;",
    );
    let original = bytes.clone();

    let preview = preview_sqlite_document(&bytes).expect("sqlite preview");

    assert_eq!(bytes, original);
    assert_eq!(preview.kind, "sqlite");
    assert_eq!(preview.summary, "2 tables");
    assert!(!preview.truncated);
    assert!(preview.warnings.is_empty());
    assert_eq!(preview.sections.len(), 2);
    let logins = &preview.sections[0];
    assert_eq!(logins.title, "Table: logins");
    assert_eq!(
        logins.lines,
        vec![
            "id | url | username | note",
            "1 | http://3w.jlzb.vip/login | admin | [blob 2 bytes]",
            "2 | https://example.com | alice | NULL",
        ]
    );
    let table = logins.table.as_ref().expect("login table");
    assert_eq!(table.columns, vec!["id", "url", "username", "note"]);
    assert_eq!(
        table.rows,
        vec![
            vec!["1", "http://3w.jlzb.vip/login", "admin", "[blob 2 bytes]"],
            vec!["2", "https://example.com", "alice", "NULL"],
        ]
    );
    let meta = &preview.sections[1];
    assert_eq!(meta.title, "Table: meta");
    assert_eq!(meta.lines, vec!["key | value", "schema | 1"]);
    assert_eq!(
        meta.table.as_ref().expect("meta table").rows,
        vec![vec!["schema", "1"]]
    );
}

#[test]
fn sqlite_preview_rejects_invalid_and_truncated_headers() {
    for bytes in [
        &b""[..],
        &b"not a sqlite database"[..],
        &b"SQLite format 3\0"[..],
        &[0; 100][..],
    ] {
        let error = preview_sqlite_document(bytes).expect_err("invalid header");
        assert!(matches!(&error, SqlitePreviewError::InvalidHeader));
        assert_eq!(error.to_string(), "SQLite header is invalid");
    }
}

#[test]
fn sqlite_preview_preserves_parse_error_message_prefix() {
    let mut bytes = vec![0; 100];
    bytes[..16].copy_from_slice(b"SQLite format 3\0");

    let error = preview_sqlite_document(&bytes).expect_err("malformed database");

    assert!(matches!(&error, SqlitePreviewError::Parse(_)));
    assert!(error.to_string().starts_with("sqlite parse error: "));
}

#[test]
fn sqlite_preview_marks_only_rows_beyond_the_fifty_row_limit() {
    for count in [50, 51] {
        let mut connection = Connection::open_in_memory().expect("open fixture");
        connection
            .execute_batch("CREATE TABLE events(id INTEGER PRIMARY KEY, value TEXT)")
            .expect("create events");
        for index in 0..count {
            connection
                .execute(
                    "INSERT INTO events(value) VALUES (?1)",
                    [format!("row-{index}")],
                )
                .expect("insert event");
        }
        let bytes = connection.serialize("main").expect("serialize fixture");

        let preview = preview_sqlite_document(&bytes).expect("sqlite preview");

        assert_eq!(preview.truncated, count > 50);
        assert_eq!(preview.summary, "1 tables");
        let section = &preview.sections[0];
        assert_eq!(section.lines.len(), 51);
        assert_eq!(section.lines.last().expect("last line"), "50 | row-49");
        let table = section.table.as_ref().expect("events table");
        assert_eq!(table.rows.len(), 50);
        assert_eq!(table.rows.last().expect("last row"), &vec!["50", "row-49"]);
        let warnings = if count > 50 {
            vec!["table events: row preview limited to 50 rows"]
        } else {
            Vec::new()
        };
        assert_eq!(preview.warnings, warnings);
    }
}

#[test]
fn sqlite_preview_marks_only_tables_beyond_the_twenty_table_limit() {
    for count in [20, 21] {
        let mut connection = Connection::open_in_memory().expect("open fixture");
        for index in (0..count).rev() {
            connection
                .execute_batch(&format!("CREATE TABLE table_{index:02}(value TEXT)"))
                .expect("create table");
        }
        let bytes = connection.serialize("main").expect("serialize fixture");

        let preview = preview_sqlite_document(&bytes).expect("sqlite preview");

        assert_eq!(preview.truncated, count > 20);
        assert_eq!(preview.summary, "20 tables");
        assert!(preview.warnings.is_empty());
        assert_eq!(preview.sections.len(), 20);
        for (index, section) in preview.sections.iter().enumerate() {
            assert_eq!(section.title, format!("Table: table_{index:02}"));
            assert_eq!(section.lines, vec!["value"]);
            assert!(section.table.as_ref().expect("empty table").rows.is_empty());
        }
    }
}

#[test]
fn sqlite_preview_quotes_table_names_and_formats_all_value_kinds() {
    let bytes = database_bytes(
        "CREATE TABLE \"odd\"\"name\"(missing, number, fraction, text, raw_text, binary);
         INSERT INTO \"odd\"\"name\" VALUES(NULL, -17, 1.25, '  padded text  ', CAST(X'FF6162' AS TEXT), X'000102');",
    );

    let preview = preview_sqlite_document(&bytes).expect("sqlite preview");

    assert_eq!(preview.summary, "1 tables");
    assert_eq!(preview.sections[0].title, "Table: odd\"name");
    assert_eq!(
        preview.sections[0].lines,
        vec![
            "missing | number | fraction | text | raw_text | binary",
            "NULL | -17 | 1.25 | padded text | �ab | [blob 3 bytes]",
        ]
    );
    assert_eq!(
        preview.sections[0]
            .table
            .as_ref()
            .expect("values table")
            .rows,
        vec![vec![
            "NULL",
            "-17",
            "1.25",
            "padded text",
            "�ab",
            "[blob 3 bytes]"
        ]]
    );
}

#[test]
fn sqlite_preview_bounds_unicode_cells_and_rows_without_changing_truncation_status() {
    let mut connection = Connection::open_in_memory().expect("open fixture");
    connection
        .execute_batch("CREATE TABLE text(value TEXT, tail TEXT)")
        .expect("create text table");
    connection
        .execute(
            "INSERT INTO text VALUES(?1, ?2)",
            [format!("  {}  ", "猫".repeat(301)), "z".repeat(301)],
        )
        .expect("insert unicode values");
    let bytes = connection.serialize("main").expect("serialize fixture");

    let preview = preview_sqlite_document(&bytes).expect("sqlite preview");

    assert!(!preview.truncated);
    assert!(preview.warnings.is_empty());
    let section = &preview.sections[0];
    assert_eq!(
        section.lines,
        vec!["value | tail".to_string(), "猫".repeat(300)]
    );
    assert_eq!(
        section.table.as_ref().expect("text table").rows,
        vec![vec!["猫".repeat(300), "z".repeat(300)]]
    );
}

#[test]
fn sqlite_preview_retains_successful_tables_and_original_table_error_warning() {
    let bytes = database_bytes(
        "CREATE TABLE available(value TEXT);
         INSERT INTO available VALUES('visible');
         PRAGMA writable_schema=ON;
         INSERT INTO sqlite_master(type, name, tbl_name, rootpage, sql) VALUES
           ('table', 'unavailable', 'unavailable', 0,
            'CREATE VIRTUAL TABLE unavailable USING evidence_preview_missing_module');
         PRAGMA writable_schema=OFF;",
    );

    let preview = preview_sqlite_document(&bytes).expect("partial sqlite preview");

    assert_eq!(preview.summary, "2 tables");
    assert_eq!(preview.sections.len(), 1);
    assert_eq!(preview.sections[0].title, "Table: available");
    assert_eq!(preview.sections[0].lines, vec!["value", "visible"]);
    assert!(!preview.truncated);
    assert_eq!(
        preview.warnings,
        vec!["table unavailable: no such module: evidence_preview_missing_module"]
    );
}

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
