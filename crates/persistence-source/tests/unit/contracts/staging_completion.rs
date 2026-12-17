use crate::staging::{EnumerationCheckpoint, EnumerationCounts, StagingRepo};

const COUNTS: EnumerationCounts = EnumerationCounts {
    file_count: 5,
    dir_count: 2,
    total_size: 12_345,
};
use crate::tests::sql_support::SqlTestAccess;

#[test]
fn completion_failure_does_not_publish_done_or_partial_counters() {
    let mut conn = crate::tests::fixtures::bare_staging();
    StagingRepo::set_staging_meta(&conn, "status", "running").unwrap();
    conn.execute_batch("CREATE TRIGGER reject_done BEFORE INSERT ON staging_meta WHEN NEW.key = 'status' AND NEW.value = 'done' BEGIN SELECT RAISE(ABORT, 'synthetic completion failure'); END").unwrap();
    assert!(StagingRepo::complete_enum(&mut conn, COUNTS).is_err());
    assert!(conn.is_autocommit());
    assert_eq!(
        StagingRepo::get_staging_meta(&conn, "status")
            .unwrap()
            .as_deref(),
        Some("running")
    );
    assert_eq!(
        StagingRepo::get_staging_meta(&conn, "file_count").unwrap(),
        None
    );
    assert_eq!(
        StagingRepo::enumeration_checkpoint(&conn).unwrap(),
        EnumerationCheckpoint::Incomplete
    );
    assert_eq!(
        StagingRepo::get_staging_meta(&conn, "total_size").unwrap(),
        None
    );
    conn.execute_batch("DROP TRIGGER reject_done").unwrap();
    StagingRepo::complete_enum(&mut conn, COUNTS).unwrap();
    assert_eq!(
        StagingRepo::get_staging_meta(&conn, "status")
            .unwrap()
            .as_deref(),
        Some("done")
    );
    assert_eq!(
        StagingRepo::get_staging_meta(&conn, "file_count")
            .unwrap()
            .as_deref(),
        Some("5")
    );
    assert_eq!(
        StagingRepo::get_staging_meta(&conn, "dir_count")
            .unwrap()
            .as_deref(),
        Some("2")
    );
    assert_eq!(
        StagingRepo::enumeration_checkpoint(&conn).unwrap(),
        EnumerationCheckpoint::Done(COUNTS)
    );
}

#[test]
fn a_done_checkpoint_without_valid_counters_is_not_reusable() {
    let conn = crate::tests::fixtures::bare_staging();
    for (key, value) in [("status", "done"), ("file_count", "5"), ("dir_count", "2")] {
        StagingRepo::set_staging_meta(&conn, key, value).unwrap();
    }
    assert!(StagingRepo::enumeration_checkpoint(&conn).is_err());
    StagingRepo::set_staging_meta(&conn, "total_size", "-1").unwrap();
    assert!(StagingRepo::enumeration_checkpoint(&conn).is_err());
}
