use super::*;
use persistence_source::staging::StagingWriteAccess;
use persistence_source::test_fixtures as fixtures;

#[test]
fn staging_preserves_unix_inode_type_and_permissions() {
    let stage = fixtures::in_memory().unwrap();
    let mut writer = stage.file_writer().unwrap();
    let mut node = evidence_core::filesystem::root_node();
    node.name = "worker.service".into();
    node.path = "etc/systemd/system/multi-user.target.wants/worker.service".into();
    node.is_dir = false;
    node.unix_mode = Some(0o120777);
    let entry = evidence_access::file_service::catalog_entry::child(
        &DataSourceId("source".into()),
        &FileEntryId("parent".into()),
        &FileEntryId("service-link".into()),
        &node,
    );
    writer.insert(4, &entry).unwrap();
    let mode = fixtures::file(&stage, "service-link")
        .unwrap()
        .unwrap()
        .unix_mode
        .unwrap();
    assert_eq!(mode, 0o120777);
    assert_eq!(mode & 0o170000, 0o120000);
}
