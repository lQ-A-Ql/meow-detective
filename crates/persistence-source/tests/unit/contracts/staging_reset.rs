use crate::staging::{StagingRepo, StagingSession};
use crate::tests::sql_support::SqlTestAccess;

#[test]
fn partition_staging_reset_clears_rows_and_transient_metadata_only() {
    let temporary = tempfile::TempDir::new().unwrap();
    let mut connection = StagingSession::open_partition(temporary.path(), "source-a", 5)
        .expect("open partition staging");
    connection
        .execute(
            "INSERT INTO file_entries
             (id, data_source_id, path, name, entry_type, partition_index)
             VALUES ('mft:5:5', 'source-a', '\\', '\\', 'directory', 5)",
            [],
        )
        .unwrap();
    for (key, value) in [
        ("status", "failed"),
        ("error", "old failure"),
        ("merged", "true"),
        ("enum_strategy", "mft"),
        ("mft_records", "100"),
        ("file_count", "90"),
        ("dir_count", "10"),
        ("source_identity", "keep-me"),
    ] {
        StagingRepo::set_staging_meta(&connection, key, value).unwrap();
    }

    StagingRepo::reset_partition_staging(&mut connection).unwrap();

    assert_eq!(StagingRepo::staging_db_row_count(&connection).unwrap(), 0);
    for key in [
        "status",
        "error",
        "merged",
        "enum_strategy",
        "mft_records",
        "file_count",
        "dir_count",
    ] {
        assert_eq!(
            StagingRepo::get_staging_meta(&connection, key).unwrap(),
            None
        );
    }
    assert_eq!(
        StagingRepo::get_staging_meta(&connection, "source_identity").unwrap(),
        Some("keep-me".to_string())
    );
}
