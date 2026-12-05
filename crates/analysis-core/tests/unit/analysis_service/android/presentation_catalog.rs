use super::*;
use domain::{DataSourceId, EntryType, FileEntryId};
use persistence_source::fjall::instrumentation;

#[test]
fn package_paths_and_restrictions_share_one_native_catalog_read() {
    let root = tempfile::tempdir().unwrap();
    let connection = persistence_source::control::opening::open_source_database(
        &root.path().join("source.db"),
        "source",
    )
    .unwrap();
    let entries = [
        entry("a", "app/org.relative/base.apk"),
        entry("b", "app/org.split/split_config.apk"),
        entry("c", "[P2]/app/org.leaf/base.apk"),
        entry("d", "system/users/10/package-restrictions.xml"),
        entry("e", "system/users/0/package-restrictions.xml"),
    ];
    FileRepo::new(&connection).insert_batch(&entries).unwrap();
    instrumentation::enable();
    instrumentation::reset();
    let catalog = PresentationCatalog::load(&connection).unwrap();
    assert_eq!(instrumentation::snapshot().scan_entries, 5);
    instrumentation::reset();
    for (path, expected) in [
        ("/data/app/org.relative", "a"),
        ("/data/app/org.relative/base.apk", "a"),
        ("/data/app/org.split", "b"),
    ] {
        assert_eq!(catalog.apk(path).unwrap().id.0, expected);
    }
    assert!(catalog.apk("/data/app/missing").is_none());
    assert!(catalog.apk("/missing/org.leaf").is_none());
    assert_eq!(catalog.restrictions.len(), 2);
    assert_eq!(catalog.restrictions[0].id.0, "e");
    assert_eq!(instrumentation::snapshot().scan_entries, 0);
    assert_eq!(instrumentation::snapshot().point_reads, 0);
}

fn entry(id: &str, path: &str) -> FileEntry {
    FileEntry {
        id: FileEntryId(id.into()),
        parent_id: None,
        data_source_id: DataSourceId("source".into()),
        path: path.into(),
        name: path.rsplit('/').next().unwrap().into(),
        entry_type: EntryType::File,
        size: Some(1),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: false,
        archive: false,
        unix_mode: None,
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    }
}
