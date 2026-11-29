use persistence_fjall::{
    CatalogEntryType, CatalogRecordStore, DatabaseConfig, FileEntryRecord, PersistMode,
};

fn record(id: &str, source: &str, path: &str, name: &str) -> FileEntryRecord {
    FileEntryRecord {
        id: id.into(),
        parent_id: None,
        data_source_id: source.into(),
        path: path.into(),
        name: name.into(),
        entry_type: CatalogEntryType::File,
        size: Some(1),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        read_only: true,
        archive: false,
        encrypted: Some(false),
        created: None,
        modified: None,
        accessed: None,
        changed: None,
        hash_sha256: None,
        partition_index: Some(17),
        unix_mode: None,
    }
}

#[test]
fn fact_indexes_preserve_source_scope_and_remove_previous_names_and_paths() {
    let root = tempfile::tempdir().unwrap();
    let catalog = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let mut host = record("host", "source", "[P17]/etc/hostname", "hostname");
    catalog
        .upsert_batch(
            &[
                host.clone(),
                record("foreign", "other", "/etc/hostname", "hostname"),
                record(
                    "long-name",
                    "source",
                    "/etc/hostname.extra",
                    "hostname.extra",
                ),
                record(
                    "manifest",
                    "source",
                    "[P17]/etc/kubernetes/manifests/api.yaml",
                    "api.yaml",
                ),
            ],
            PersistMode::SyncAll,
        )
        .unwrap();
    let snapshot = catalog.read_snapshot();
    let exact = catalog
        .facts_by_name(&snapshot, "source", "HOSTNAME", true, None, 32)
        .unwrap();
    assert_eq!(exact.records, [host.clone()]);
    assert_eq!(
        catalog
            .facts_by_name(&snapshot, "source", "hostname", false, None, 32)
            .unwrap()
            .records
            .len(),
        2
    );
    assert_eq!(
        catalog
            .facts_by_path_prefix(&snapshot, "source", "etc/kubernetes/manifests/", None, 32)
            .unwrap()
            .records[0]
            .id,
        "manifest"
    );
    host.path = "/etc/renamed".into();
    host.name = "renamed".into();
    catalog.upsert(&host, PersistMode::SyncAll).unwrap();
    let snapshot = catalog.read_snapshot();
    assert!(catalog
        .facts_by_name(&snapshot, "source", "hostname", true, None, 32)
        .unwrap()
        .records
        .is_empty());
    assert!(catalog
        .facts_by_path_prefix(&snapshot, "source", "etc/hostname", None, 32)
        .unwrap()
        .records
        .iter()
        .all(|entry| entry.id != "host"));
    catalog
        .delete("source", "manifest", PersistMode::SyncAll)
        .unwrap();
    assert!(catalog
        .facts_by_path_prefix(
            &catalog.read_snapshot(),
            "source",
            "etc/kubernetes/manifests/",
            None,
            32
        )
        .unwrap()
        .records
        .is_empty());
}

#[test]
fn fact_indexes_page_only_matching_keys_and_accept_an_empty_catalog() {
    let root = tempfile::tempdir().unwrap();
    let catalog = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    assert!(catalog
        .facts_by_name(
            &catalog.read_snapshot(),
            "source",
            "hostname",
            true,
            None,
            32
        )
        .unwrap()
        .records
        .is_empty());
    let records = (0..600)
        .map(|index| {
            record(
                &index.to_string(),
                "source",
                &format!("[P17]/etc/kubernetes/manifests/pod-{index}.yaml"),
                &format!("pod-{index}.yaml"),
            )
        })
        .collect::<Vec<_>>();
    catalog
        .upsert_batch(&records, PersistMode::SyncAll)
        .unwrap();
    let snapshot = catalog.read_snapshot();
    let first = catalog
        .facts_by_path_prefix(&snapshot, "source", "etc/kubernetes/manifests/", None, 512)
        .unwrap();
    assert_eq!(first.records.len(), 512);
    let second = catalog
        .facts_by_path_prefix(
            &snapshot,
            "source",
            "etc/kubernetes/manifests/",
            first.next_cursor.as_deref(),
            512,
        )
        .unwrap();
    assert_eq!(second.records.len(), 88);
    assert!(second.next_cursor.is_none());
    let ids = first
        .records
        .into_iter()
        .chain(second.records)
        .map(|entry| entry.id)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(ids.len(), 600);
}
