use super::*;

fn cached_key(conn: &(impl persistence_source::SourceReadAccess + ?Sized)) -> String {
    persistence_source::test_fixtures::correlation_cache(conn, "case-1")
        .unwrap()
        .unwrap()
        .artifact_hash
}

#[test]
fn cache_refreshes_when_catalog_or_timeline_changes() {
    let conn = setup_case_db();
    insert_file(&conn.connection, "file-1", "C:/old.txt", false);
    insert_artifact(
        &conn.connection,
        "artifact-1",
        "LNK",
        Some("file-1"),
        BTreeMap::new(),
    );
    get_correlation_snapshot(&conn.connection).unwrap();
    let first = cached_key(&conn.connection);
    insert_file(&conn.connection, "file-1", "C:/new.txt", false);
    get_correlation_snapshot(&conn.connection).unwrap();
    let second = cached_key(&conn.connection);
    assert_ne!(first, second);
    let source =
        persistence_source::runtime::require_source_store_for_write(&conn.connection).unwrap();
    persistence_source::store::TimelineRecordStore::from_source_store((*source).clone())
        .upsert_batch(
            &[persistence_source::store::TimelineRecord {
                id: "timeline-1".into(),
                data_source_id: "ds-1".into(),
                source_object_id: "file-1".into(),
                parent_kind: persistence_source::store::TimelineParentKind::File,
                event_type: "FILE_MODIFIED".into(),
                timestamp: Utc::now(),
                title: "opened".into(),
                description: String::new(),
                parser_id: None,
                parser_version: None,
                confidence: None,
                source_attribution: None,
                attrs: BTreeMap::new(),
            }],
            persistence_source::store::PersistMode::Buffer,
        )
        .unwrap();
    get_correlation_snapshot(&conn.connection).unwrap();
    assert_ne!(second, cached_key(&conn.connection));
}

#[test]
fn cache_refresh_removes_deleted_artifact_nodes() {
    let conn = setup_case_db();
    insert_file(&conn.connection, "file-1", "C:/file.txt", false);
    insert_artifact(
        &conn.connection,
        "artifact-1",
        "LNK",
        Some("file-1"),
        BTreeMap::new(),
    );
    insert_artifact(
        &conn.connection,
        "artifact-2",
        "LNK",
        Some("file-1"),
        BTreeMap::new(),
    );
    get_correlation_snapshot(&conn.connection).unwrap();
    let source =
        persistence_source::runtime::require_source_store_for_write(&conn.connection).unwrap();
    persistence_source::store::ArtifactRecordStore::from_source_store((*source).clone())
        .delete(
            "ds-1",
            "artifact-1",
            persistence_source::store::PersistMode::Buffer,
        )
        .unwrap();
    let refreshed = get_correlation_snapshot(&conn.connection).unwrap();
    assert!(!refreshed
        .nodes
        .iter()
        .any(|node| node.id == "artifact:artifact-1"));
    assert!(refreshed
        .nodes
        .iter()
        .any(|node| node.id == "artifact:artifact-2"));
}

#[test]
fn cache_persists_only_the_current_revision_key() {
    let conn = setup_case_db();
    insert_file(&conn.connection, "file-1", "C:/file.txt", false);
    insert_artifact(
        &conn.connection,
        "artifact-1",
        "LNK",
        Some("file-1"),
        BTreeMap::new(),
    );
    get_correlation_snapshot(&conn.connection).unwrap();
    let key = cached_key(&conn.connection);
    let fields: Vec<_> = key.split(':').collect();
    let ["blake3", artifact, timeline, catalog, generation] = fields.as_slice() else {
        panic!("expected three input revisions and a BLAKE3 generation digest");
    };
    for revision in [artifact, timeline, catalog] {
        revision.parse::<u64>().unwrap();
    }
    blake3::Hash::from_hex(generation).unwrap();
    let ids =
        persistence_source::test_fixtures::cached_artifact_ids(&conn.connection, "case-1").unwrap();
    assert_eq!(ids, "[]");

    insert_file(&conn.connection, "file-1", "C:/moved.txt", false);
    get_correlation_snapshot_read_only(&conn.connection).unwrap();
    assert_eq!(cached_key(&conn.connection), key);
    get_correlation_snapshot(&conn.connection).unwrap();
    assert_ne!(cached_key(&conn.connection), key);
}
