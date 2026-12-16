use domain::{DataSourceId, TimelineEvent, TimelineEventId};
use persistence_source::{store::replace_source_generation, SourceWriteSession};

fn source_fixture() -> (tempfile::TempDir, SourceWriteSession) {
    let root = tempfile::tempdir().unwrap();
    let source_id = DataSourceId("derived-test-source".into());
    let connection =
        SourceWriteSession::open_or_create(&root.path().join("case"), &source_id).unwrap();
    let store = connection.open_store_for_write().unwrap().unwrap();
    replace_source_generation(&store, &source_id.0, "fixture", &"a".repeat(64)).unwrap();
    (root, connection)
}

#[test]
fn timeline_counts_include_file_activity_and_analysis_events() {
    let (_root, connection) = source_fixture();
    let events = [
        ("file-1", "FILE_MODIFIED", "timeline.file_modified"),
        ("file-2", "FILE_ACCESSED", "timeline.file_accessed"),
        ("registry-1", "REGISTRY_HIVE_LAST_WRITE", "registry.hive.v1"),
        ("execution-1", "FILE_EXECUTED", "registry.ntuser.v1"),
        ("login-1", "USER_LOGIN", "linux.wtmp"),
    ]
    .into_iter()
    .map(|(id, event_type, parser_id)| TimelineEvent {
        id: TimelineEventId(id.into()),
        source_object_id: id.into(),
        event_type: event_type.into(),
        timestamp: "2026-01-01T00:00:00Z".parse().unwrap(),
        title: event_type.into(),
        description: String::new(),
        parser_id: Some(parser_id.into()),
        parser_version: None,
        confidence: None,
        source_attribution: None,
        attrs: std::collections::BTreeMap::new(),
    })
    .collect::<Vec<_>>();
    persistence_source::repositories::timeline_repo::TimelineRepo::new(&connection)
        .insert_batch_with_case(&events, "case-1")
        .unwrap();

    persistence_source::store::instrumentation::enable();
    persistence_source::store::instrumentation::reset();
    assert_eq!(
        super::event_counts(&connection).expect("count timeline events"),
        (2, 2)
    );
    let counters = persistence_source::store::instrumentation::snapshot();
    assert_eq!(counters.scan_entries, 0);
    assert_eq!(counters.scan_calls, 0);
    assert_eq!(counters.written_actions, 0);
}

#[test]
fn timeline_counts_return_zero_for_an_empty_source() {
    let (_root, connection) = source_fixture();
    assert_eq!(super::event_counts(&connection).unwrap(), (0, 0));
}
