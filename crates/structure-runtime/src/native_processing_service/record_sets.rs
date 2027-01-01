use std::{collections::VecDeque, sync::Mutex};

use persistence_source::{
    runtime::ReadOnlySourceStorageHandle,
    store::{ScanDirection, SnapshotIdentity, SourceReadSnapshot},
};
use sha2::{Digest, Sha256};

use super::{
    admission::{check_cancel, ProcessingInput},
    NativeProcessingError, NativeProcessingKind, NativeProcessingRecordSet,
    NativeProcessingRequest,
};

const TIMELINE_POLICY: &str = "timeline-records-v2";

struct CompletedDigest {
    source: domain::structure::SourceRevisionRef,
    snapshot: SnapshotIdentity,
    revision: u64,
    records: NativeProcessingRecordSet,
}

#[derive(Default)]
pub(crate) struct TimelineDigests(Mutex<VecDeque<CompletedDigest>>);

impl TimelineDigests {
    fn collect(
        &self,
        source: &domain::structure::SourceRevisionRef,
        snapshot: &SourceReadSnapshot,
        revision: u64,
        scan: impl FnOnce() -> Result<NativeProcessingRecordSet, NativeProcessingError>,
    ) -> Result<NativeProcessingRecordSet, NativeProcessingError> {
        let cached = {
            let mut entries = self.0.lock().expect("timeline digest cache");
            entries
                .iter()
                .position(|entry| &entry.source == source)
                .and_then(|pos| entries.remove(pos))
        };
        if let Some(hit) = cached.filter(|item| {
            item.revision == revision
                && item.records.producer_policy == TIMELINE_POLICY
                && item.snapshot.matches(snapshot)
        }) {
            tracing::trace!(target: "meow_import_postprocess", stage = "timelineDigestReuse",
                records = hit.records.record_count, "reused a same-snapshot timeline digest");
            return Ok(hit.records);
        }
        let records = scan()?;
        if let Some(snapshot) = snapshot.identity().filter(|_| records.record_count > 0) {
            let mut entries = self.0.lock().expect("timeline digest cache");
            if entries.len() == 16 {
                entries.pop_front();
            }
            entries.push_back(CompletedDigest {
                source: source.clone(),
                snapshot,
                revision,
                records: records.clone(),
            });
        }
        Ok(records)
    }
}

pub(super) fn collect(
    request: &NativeProcessingRequest<'_>,
    input: &ProcessingInput,
    native: &ReadOnlySourceStorageHandle,
    snapshot: &SourceReadSnapshot,
    plugin_policy: Option<&str>,
    timeline_digests: &TimelineDigests,
    timeline_revision: u64,
) -> Result<Vec<NativeProcessingRecordSet>, NativeProcessingError> {
    let mut output = Vec::new();
    if request.kind.extracts_artifacts() {
        let policy = plugin_policy.unwrap_or_else(|| request.kind.producer_policy());
        output.push(digest_pages("artifacts", policy, request, |cursor| {
            let page = native.artifact_list_by_source_bounded(
                snapshot,
                &input.source_id.0,
                cursor,
                512,
                4 * 1024 * 1024,
            )?;
            Ok((page.records.into_iter().map(Ok), page.next_cursor))
        })?);
    }
    if request.kind.extracts_artifacts() || request.kind == NativeProcessingKind::Timeline {
        check_cancel(&request.cancel)?;
        let timeline =
            timeline_digests.collect(&input.revision, snapshot, timeline_revision, || {
                digest_pages("timeline", TIMELINE_POLICY, request, |cursor| {
                    let page = native.timeline_scan_by_source_bounded(
                        snapshot,
                        &input.source_id.0,
                        cursor,
                        512,
                        4 * 1024 * 1024,
                    )?;
                    let records = page.records.into_iter().map(serde_json::to_value);
                    Ok((records, page.next_cursor))
                })
            })?;
        output.push(timeline);
    }
    if request.kind == NativeProcessingKind::Android {
        output.push(digest_pages(
            "parser:android",
            "android.system-packages.v1",
            request,
            |cursor| {
                let page = native.parser_list_by_family(
                    snapshot,
                    &input.source_id.0,
                    "android",
                    cursor,
                    ScanDirection::Forward,
                    512,
                )?;
                Ok((page.records.into_iter().map(Ok), page.next_cursor))
            },
        )?);
    }
    Ok(output)
}

fn digest_pages<T: serde::Serialize, I: Iterator<Item = serde_json::Result<T>>>(
    collection: &str,
    producer_policy: &str,
    request: &NativeProcessingRequest<'_>,
    mut fetch: impl FnMut(Option<&[u8]>) -> Result<(I, Option<Vec<u8>>), NativeProcessingError>,
) -> Result<NativeProcessingRecordSet, NativeProcessingError> {
    let mut digest = Sha256::new();
    let mut cursor = None;
    let mut count = 0u64;
    let mut bytes = Vec::new();
    loop {
        check_cancel(&request.cancel)?;
        let (records, next) = fetch(cursor.as_deref())?;
        for record in records {
            check_cancel(&request.cancel)?;
            bytes.clear();
            serde_json::to_writer(&mut bytes, &record?)?;
            digest.update((bytes.len() as u64).to_le_bytes());
            digest.update(&bytes);
            count = count
                .checked_add(1)
                .ok_or(NativeProcessingError::CountOverflow)?;
        }
        cursor = next;
        if cursor.is_none() {
            break;
        }
    }
    Ok(NativeProcessingRecordSet {
        collection: collection.into(),
        producer_policy: producer_policy.into(),
        record_count: count,
        records_sha256: hex::encode(digest.finalize()),
    })
}
