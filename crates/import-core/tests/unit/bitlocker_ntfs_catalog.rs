use super::*;
use crate::tests::{
    ntfs_fixture,
    staging_support::{catalog_records, seed_placeholder, NativeSourceFixture},
};
use persistence_source::{control, runtime, store, SourceWriteSession};

#[test]
fn plaintext_reader_updates_only_the_requested_partition_of_a_verified_clone() {
    let root = tempfile::tempdir().unwrap();
    let id = DataSourceId("unlocked-source".into());
    let parent = NativeSourceFixture::new(root.path(), &id.0);
    let sibling = seed_placeholder(&parent.conn, &id.0, 1, "other");
    let target = seed_placeholder(&parent.conn, &id.0, 2, "locked");
    let before = parent.catalog_records();
    let cancel = AtomicBool::new(false);
    let digest = store::publish_source_projection_complete(&parent.storage, &id.0).unwrap();
    let store = runtime::require_source_store_for_write(&parent.conn).unwrap();
    store::seal_source_generation_with_control(
        &store,
        &id.0,
        "parent",
        &digest,
        &cancel,
        |_, _| {},
    )
    .unwrap();
    let handle = runtime::require_source_store(&parent.conn).unwrap();
    let attempt = uuid::Uuid::new_v4().to_string();
    let generation =
        control::source_dir(root.path(), &id).join(format!("source.fjall.build.{attempt}"));
    let copy = store::clone_catalog_generation_from_read_default(
        &handle,
        &id.0,
        &generation,
        &cancel,
        |_| {},
    )
    .unwrap();
    drop(copy);
    let database =
        persistence_source::publication::source_build_db_path(root.path(), &id, &attempt).unwrap();
    let conn = SourceWriteSession::open_at_path(&database, &id.0).unwrap();
    let path = root.path().join("partition.raw");
    std::fs::write(&path, ntfs_fixture::image(96)).unwrap();
    let reader = evidence_core::RawImageReader::open(&path).unwrap();
    let result = enumerate(&conn, &id, 2, "NTFS", Box::new(reader), &cancel, None).unwrap();
    assert_eq!((result.file_count, result.dir_count), (81, 1));
    assert!(result.diagnostics.is_empty());
    assert_eq!(parent.catalog_records(), before);
    let after = catalog_records(&conn);
    assert_eq!(after.len(), 83);
    assert_eq!(
        before.iter().find(|row| row.id == sibling),
        after.iter().find(|row| row.id == sibling)
    );
    assert!(after
        .iter()
        .any(|row| row.id == target && row.path.is_empty()));
    assert!(after
        .iter()
        .any(|row| row.id == "mft:2:95" && row.parent_id.as_ref() == Some(&target)));
}
