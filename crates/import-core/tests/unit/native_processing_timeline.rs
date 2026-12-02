crate::native_source_test_support!();

use domain::{TimelineEvent, TimelineEventId};
use test_support::NativeSourceFixture;

#[test]
fn timeline_counts_include_file_activity_and_analysis_events() {
    let fixture = NativeSourceFixture::new("derived-test-source", "case-1");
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
    persistence_source::repositories::timeline_repo::TimelineRepo::new(&fixture.connection)
        .insert_batch_with_case(&events, "case-1")
        .unwrap();

    persistence_source::fjall::instrumentation::enable();
    persistence_source::fjall::instrumentation::reset();
    assert_eq!(
        super::event_counts(&fixture.connection).expect("count timeline events"),
        (2, 2)
    );
    let counters = persistence_source::fjall::instrumentation::snapshot();
    assert_eq!(counters.scan_entries, 0);
    assert_eq!(counters.scan_calls, 0);
    assert_eq!(counters.written_actions, 0);
}

#[test]
fn timeline_counts_return_zero_for_an_empty_source() {
    let fixture = NativeSourceFixture::new("derived-test-source", "case-1");
    assert_eq!(super::event_counts(&fixture.connection).unwrap(), (0, 0));
}
