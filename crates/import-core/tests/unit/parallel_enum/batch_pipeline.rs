use super::*;
use crate::parallel_enum::ntfs::arena::Scanned;

#[test]
fn active_ranges_return_their_credits_on_transfer_or_error() {
    let window = MftWindow::new(2);
    let first = window.reserve(0).unwrap();
    assert!(window.reserve(0).is_none());
    let second = window.reserve(10).unwrap();
    assert!(window.reserve(20).is_none());
    drop(second);
    assert!(window.reserve(20).is_some());
    drop(first);
    assert_eq!(window.outstanding(), 0);
}

#[test]
fn incomplete_overlapping_and_duplicate_scan_ranges_are_rejected() {
    let batch = |start_record, scanned_records| MftBatch {
        start_record,
        scanned_records,
        logical_bytes: scanned_records * 1024,
        records: Vec::new(),
        lease: None,
    };
    let mut scan = Scanned::default();
    scan.accept(&mut batch(0, 10)).unwrap();
    assert!(scan.accept(&mut batch(0, 10)).is_err());
    for start in [9, 11] {
        let mut scan = Scanned::default();
        scan.accept(&mut batch(start, 10)).unwrap();
        scan.accept(&mut batch(0, 10)).unwrap();
        assert!(
            matches!(scan.complete(start + 10), Err(crate::parallel_enum::ParallelEnumError::MftParams(message)) if message.contains("gap"))
        );
    }
}
