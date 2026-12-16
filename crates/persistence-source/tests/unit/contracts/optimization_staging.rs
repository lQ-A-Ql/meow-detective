use crate::staging::{NtfsStagingRepo, NTFS_STAGING_LAYOUT_VERSION};
use crate::tests::sql_support::SqlTestAccess;
#[test]
fn numeric_layout_is_versioned_and_clear_preserves_layout() {
    let c = crate::tests::fixtures::bare_staging();
    NtfsStagingRepo::ensure_schema(&c).unwrap();
    assert_eq!(
        NtfsStagingRepo::meta(&c, "layout_version")
            .unwrap()
            .as_deref(),
        Some(NTFS_STAGING_LAYOUT_VERSION)
    );
    NtfsStagingRepo::set_meta(&c, "attempt", "a").unwrap();
    NtfsStagingRepo::clear(&c).unwrap();
    assert_eq!(NtfsStagingRepo::meta(&c, "attempt").unwrap(), None)
}
#[test]
fn numeric_staging_projects_ids_and_resets_partition_layout() {
    let temporary = tempfile::tempdir().unwrap();
    let mut source =
        crate::staging::StagingSession::open_partition(temporary.path(), "source", 2).unwrap();
    NtfsStagingRepo::begin(&source, "source", 2).unwrap();
    source.execute_batch("INSERT INTO ntfs_entries(record_num,sequence_num,name,entry_type,deleted,hidden,system,read_only,archive) VALUES(5,7,'root',1,0,0,0,0,0)").unwrap();
    let id: String = source
        .query_row("SELECT id FROM file_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(id, "mft:2:5");
    crate::staging::StagingRepo::reset_partition_staging(&mut source).unwrap();
    assert!(!NtfsStagingRepo::is_numeric(&source).unwrap());
    source.execute_batch("INSERT INTO file_entries(id,data_source_id,path,name,entry_type) VALUES('generic','source','','root','directory')").unwrap();
    assert_eq!(
        source
            .query_row("SELECT COUNT(*) FROM ntfs_entries", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}
