use persistence_source::runtime::ReadWriteStorageRuntime;
use persistence_source::store::{
    read_meta_record, write_meta_records_batch_idempotent, MetaBatchEntry, MetaKeySegment,
    MetaRecord, MetaWriteOutcome, WriteDurability,
};

fn entry(index: u64, payload: &[u8]) -> MetaBatchEntry<'static> {
    MetaBatchEntry {
        family: "trace-index",
        segments: vec![MetaKeySegment::U64(index)],
        record: MetaRecord {
            record_kind: "trace-index".into(),
            schema_version: 1,
            record_id: index.to_string(),
            source_id: "source".into(),
            revision: 1,
            payload: payload.to_vec(),
        },
    }
}

#[test]
fn replay_skips_identical_records_and_conflicts_never_publish_a_partial_batch() {
    let root = tempfile::tempdir().unwrap();
    let store = ReadWriteStorageRuntime::open(root.path()).unwrap().source();
    let write = |items| {
        write_meta_records_batch_idempotent(&store, items, WriteDurability::SyncAll, true).unwrap()
    };
    assert_eq!(write(vec![entry(1, b"a")]), MetaWriteOutcome::Written);
    assert_eq!(
        write(vec![entry(1, b"a"), entry(2, b"b")]),
        MetaWriteOutcome::Written
    );
    assert_eq!(
        write(vec![entry(1, b"a"), entry(2, b"b")]),
        MetaWriteOutcome::Unchanged
    );
    assert_eq!(
        write(vec![entry(0, b"new"), entry(2, b"changed")]),
        MetaWriteOutcome::Conflict
    );
    assert_eq!(
        write(vec![entry(0, b"new"), entry(0, b"conflict")]),
        MetaWriteOutcome::Conflict
    );
    let read =
        |index| read_meta_record(&store, "trace-index", &[MetaKeySegment::U64(index)]).unwrap();
    assert!(read(0).is_none());
    assert_eq!(read(2).unwrap(), entry(2, b"b").record);
}
