use persistence_source::store::PersistMode;
use persistence_source::store::SourceStore;
use persistence_source::store::TimelineProjectionState;
use persistence_source::store::TimelineProjectionStatePayload;
use persistence_source::test_fixtures::timeline_projection_marker_envelope;
use persistence_source::test_fixtures::KeyspaceName;

pub fn mark_complete(store: &SourceStore, source_id: &str, event_count: u64) {
    let payload = TimelineProjectionStatePayload::new(
        TimelineProjectionState::Complete,
        format!("fixture:{source_id}"),
        event_count,
        0,
        0,
        None,
    );
    let (key, envelope) = timeline_projection_marker_envelope(source_id, &payload).unwrap();
    store
        .write_envelope(KeyspaceName::Meta, key, &envelope, PersistMode::SyncAll)
        .unwrap();
}
