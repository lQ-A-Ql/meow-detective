use super::*;

fn batch(start: u64, count: u64, lease: Option<MftBatchLease>) -> MftBatch {
    MftBatch {
        start_record: start,
        scanned_records: count,
        logical_bytes: count * 1024,
        records: Vec::new(),
        lease,
    }
}

#[test]
fn window_credits_cover_running_reorder_and_active_consumer() {
    let window = OrderedMftWindow::new(2);
    let first = window.reserve(0).unwrap();
    let second = window.reserve(10).unwrap();
    assert!(window.reserve(20).is_none());
    window.submit(batch(10, 10, Some(second))).unwrap();
    assert!(window.take_next().is_none());
    window.submit(batch(0, 10, Some(first))).unwrap();
    let consuming = window.take_next().unwrap();
    assert_eq!(consuming.start_record, 0);
    assert!(window.reserve(20).is_none(), "taking is not consuming");
    drop(consuming);
    assert!(window.reserve(20).is_some());
    assert_eq!(window.take_next().unwrap().start_record, 10);
}

#[test]
fn dropped_dispatch_returns_credit_and_duplicate_or_empty_batches_are_rejected() {
    let window = OrderedMftWindow::new(1);
    let lease = window.reserve(0).unwrap();
    assert!(window.reserve(0).is_none());
    drop(lease);
    let lease = window.reserve(0).unwrap();
    assert!(window.submit(batch(0, 0, Some(lease))).is_err());
    let lease = window.reserve(0).unwrap();
    window.submit(batch(0, 5, Some(lease))).unwrap();
    assert!(window.submit(batch(0, 5, None)).is_err());
    assert_eq!(window.take_next().unwrap().scanned_records, 5);
    assert!(window.reserve(0).is_none());
}

#[test]
fn credit_is_owned_by_its_window() {
    let first = OrderedMftWindow::new(1);
    let second = OrderedMftWindow::new(1);
    let lease = first.reserve(0).unwrap();
    assert!(second.submit(batch(0, 1, Some(lease))).is_err());
    assert_eq!(first.outstanding(), 0);
}
