use crate::tests::sql_support::SqlTestAccess;
#[test]
fn source_build_database_supports_long_workspace_paths_and_read_only_reopen() {
    let workspace =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/sqlite-path-tests");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::tempdir_in(workspace).unwrap();
    let directory = root
        .path()
        .join("a".repeat(90))
        .join("b".repeat(90))
        .join("c".repeat(40));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("source.db.build.01234567-0123-0123-0123-012345678901");
    assert!(path.to_string_lossy().len() > 260);
    let connection = crate::control::database::open_or_create(&path).unwrap();
    connection
        .execute(
            "INSERT INTO source_meta(key,value) VALUES ('test.path','retained')",
            [],
        )
        .unwrap();
    drop(connection);
    let connection = crate::control::database::open_read_only(&path).unwrap();
    let value: String = connection
        .query_row(
            "SELECT value FROM source_meta WHERE key='test.path'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(value, "retained");
    drop(connection);
    let connection = crate::SourceReadSession::open_at_path(&path).unwrap();
    let value: String = connection
        .query_row(
            "SELECT value FROM source_meta WHERE key='test.path'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(value, "retained");
}
