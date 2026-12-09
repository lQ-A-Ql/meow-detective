fn source_connection(root: &std::path::Path) -> rusqlite::Connection {
    let path = root.join("source.db");
    let connection =
        persistence_source::control::opening::open_source_database(&path, "source-1").unwrap();
    persistence_source::runtime::open_store_for_write(&connection)
        .unwrap()
        .expect("initialize Fjall source generation");
    connection
}

#[test]
fn catalog_staging_rejects_corrupt_timestamps() {
    let root = tempfile::tempdir().unwrap();
    let source = source_connection(root.path());
    let stage = stage_catalog(root.path(), 1);
    stage
        .execute(
            "UPDATE file_entries SET modified_at='invalid-date' WHERE id='file-1'",
            [],
        )
        .unwrap();
    assert!(persistence_source::staging::merge_staging_catalog(
        &source,
        &stage,
        "source-1",
        1,
        "Partition",
    )
    .is_err());
}

fn stage_catalog(root: &std::path::Path, partition: usize) -> rusqlite::Connection {
    let stage =
        persistence_sqlite::connection::open_staging(&root.join(format!("stage-{partition}.db")))
            .unwrap();
    for (id, parent, path, name, kind) in [
        (
            format!("raw-{partition}"),
            None,
            format!("[P{partition}]"),
            "/",
            "directory",
        ),
        (
            format!("dir-{partition}"),
            Some(format!("raw-{partition}")),
            format!("[P{partition}]/sub"),
            "sub",
            "directory",
        ),
        (
            format!("file-{partition}"),
            Some(format!("dir-{partition}")),
            format!("[P{partition}]/sub/note.txt"),
            "note.txt",
            "file",
        ),
    ] {
        stage.execute("INSERT INTO file_entries(id,parent_id,data_source_id,path,name,entry_type,partition_index,encrypted) VALUES (?1,?2,'source-1',?3,?4,?5,?6,NULL)",rusqlite::params![id,parent,path,name,kind,partition]).unwrap();
    }
    stage
}

fn stage_catalog_with_orphan(root: &std::path::Path, partition: usize) -> rusqlite::Connection {
    let stage =
        persistence_sqlite::connection::open_staging(&root.join(format!("stage-{partition}.db")))
            .unwrap();
    stage
        .execute(
            "INSERT INTO file_entries(id,parent_id,data_source_id,path,name,entry_type,partition_index,encrypted)
             VALUES ('raw-orphan',NULL, 'source-1', '[P1]', '/', 'directory', 1, NULL)",
            [],
        )
        .unwrap();
    stage
        .execute(
            "INSERT INTO file_entries(id,parent_id,data_source_id,path,name,entry_type,partition_index,encrypted,deleted)
             VALUES ('deleted-orphan','raw-orphan','source-1','/$DeletedOrphans/deleted-orphan','$dpx$.tmp','directory',1,NULL,1)",
            [],
        )
        .unwrap();
    stage.execute(
        "INSERT INTO file_entries(id,parent_id,data_source_id,path,name,entry_type,partition_index,encrypted)
         VALUES ('unresolved-orphan','raw-orphan','source-1','/$Unresolved/42-stray','stray','directory',1,NULL)",
        [],
    ).unwrap();
    stage
}

#[test]
fn catalog_staging_merge_folds_roots_and_replays_without_duplicates() {
    let root = tempfile::tempdir().unwrap();
    let main = source_connection(root.path());
    let stores = (1..=2)
        .map(|partition| (partition, stage_catalog(root.path(), partition)))
        .collect::<Vec<_>>();
    for _ in 0..2 {
        for (partition, stage) in &stores {
            assert_eq!(
                persistence_source::staging::merge_staging_catalog(
                    &main,
                    stage,
                    "source-1",
                    *partition,
                    "Partition"
                )
                .unwrap(),
                2
            );
        }
    }
    let store = persistence_source::runtime::open_store(&main)
        .unwrap()
        .unwrap();
    let catalog = persistence_fjall::CatalogRecordStore::from_source_store((*store).clone());
    let snapshot = catalog.read_snapshot();
    let page = catalog
        .list_all(
            &snapshot,
            "source-1",
            None,
            persistence_fjall::ScanDirection::Forward,
            20,
        )
        .unwrap();
    assert_eq!(page.records.len(), 6);
    assert!(!page
        .records
        .iter()
        .any(|record| record.id.starts_with("raw-")));
    for partition in [1, 2] {
        let file = catalog
            .get(&snapshot, "source-1", &format!("file-{partition}"))
            .unwrap()
            .unwrap();
        assert_eq!(file.partition_index, Some(partition));
        assert_eq!(file.path, format!("[P{partition}]/sub/note.txt"));
        assert_eq!(file.encrypted, None);
        let directory = catalog
            .get(&snapshot, "source-1", &format!("dir-{partition}"))
            .unwrap()
            .unwrap();
        assert_eq!(
            directory.parent_id,
            Some(format!("partition-root:source-1:{partition}"))
        );
    }
    let error = persistence_source::staging::merge_staging_catalog(
        &main,
        &stores[0].1,
        "source-2",
        1,
        "Partition",
    )
    .unwrap_err();
    assert!(error
        .to_string()
        .contains("catalog staging source identity mismatch"));
}

#[test]
fn catalog_staging_groups_top_level_orphans_under_a_bounded_root_node() {
    let root = tempfile::tempdir().unwrap();
    let main = source_connection(root.path());
    let stage = stage_catalog_with_orphan(root.path(), 1);
    assert_eq!(
        persistence_source::staging::merge_staging_catalog(
            &main,
            &stage,
            "source-1",
            1,
            "Partition 1"
        )
        .unwrap(),
        2
    );
    let store = persistence_source::runtime::open_store(&main)
        .unwrap()
        .unwrap();
    let catalog = persistence_fjall::CatalogRecordStore::from_source_store((*store).clone());
    let snapshot = catalog.read_snapshot();
    let root_record = catalog
        .list_by_parent(
            &snapshot,
            "source-1",
            None,
            None,
            persistence_fjall::ScanDirection::Forward,
            10,
        )
        .unwrap()
        .records
        .into_iter()
        .find(|record| record.partition_index == Some(1))
        .unwrap();
    let groups = catalog
        .list_directories_by_parent(
            &snapshot,
            "source-1",
            Some(&root_record.id),
            None,
            persistence_fjall::ScanDirection::Forward,
            10,
        )
        .unwrap()
        .records;
    assert_eq!(groups.len(), 2);
    let deleted_group = groups
        .iter()
        .find(|group| group.name == "$DeletedOrphans")
        .unwrap();
    let unresolved_group = groups
        .iter()
        .find(|group| group.name == "$Unresolved")
        .unwrap();
    assert_eq!(deleted_group.path, "/$DeletedOrphans");
    assert!(deleted_group.hidden);
    assert!(deleted_group.system);
    assert_eq!(
        catalog
            .get(&snapshot, "source-1", "unresolved-orphan")
            .unwrap()
            .unwrap()
            .parent_id,
        Some(unresolved_group.id.clone())
    );
    let orphan = catalog
        .list_directories_by_parent(
            &snapshot,
            "source-1",
            Some(&deleted_group.id),
            None,
            persistence_fjall::ScanDirection::Forward,
            10,
        )
        .unwrap()
        .records;
    assert_eq!(orphan.len(), 1);
    assert_eq!(orphan[0].id, "deleted-orphan");
    assert_eq!(
        orphan[0].parent_id.as_deref(),
        Some(deleted_group.id.as_str())
    );
}
