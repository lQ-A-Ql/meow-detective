use persistence_source::fjall::TimelineProjectionStatePayload;
use sha2::{Digest, Sha256};

use super::ImportedCase;

pub(super) struct TimelineState {
    pub count: u64,
    pub sha256: String,
    pub marker: Option<TimelineProjectionStatePayload>,
}

pub(super) fn read(fixture: &ImportedCase) -> TimelineState {
    let source = persistence_source::runtime::open_source_read_only(
        &fixture.case.case_root,
        &fixture.source.0,
    )
    .unwrap();
    let snapshot = source.snapshot();
    let marker = source
        .timeline_projection_state(&snapshot, &fixture.source.0)
        .unwrap();
    let mut digest = Sha256::new();
    let mut count = 0;
    let mut cursor = None;
    loop {
        let page = source
            .timeline_scan_by_source_bounded(
                &snapshot,
                &fixture.source.0,
                cursor.as_deref(),
                512,
                4 * 1024 * 1024,
            )
            .unwrap();
        for record in page.records {
            let value = serde_json::to_value(record).unwrap();
            let bytes = serde_json::to_vec(&value).unwrap();
            digest.update((bytes.len() as u64).to_le_bytes());
            digest.update(bytes);
            count += 1;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    TimelineState {
        count,
        sha256: hex::encode(digest.finalize()),
        marker,
    }
}
