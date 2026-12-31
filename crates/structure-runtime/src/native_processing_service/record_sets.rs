use persistence_source::{
    runtime::ReadOnlySourceStorageHandle,
    store::{ScanDirection, SourceReadSnapshot},
};
use sha2::{Digest, Sha256};

use super::{
    admission::{check_cancel, ProcessingInput},
    NativeProcessingError, NativeProcessingKind, NativeProcessingRecordSet,
    NativeProcessingRequest,
};

pub(super) fn collect(
    request: &NativeProcessingRequest<'_>,
    input: &ProcessingInput,
    native: &ReadOnlySourceStorageHandle,
    snapshot: &SourceReadSnapshot,
    plugin_policy: Option<&str>,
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
        output.push(digest_pages(
            "timeline",
            "timeline-records-v2",
            request,
            |cursor| {
                let page = native.timeline_scan_by_source_bounded(
                    snapshot,
                    &input.source_id.0,
                    cursor,
                    512,
                    4 * 1024 * 1024,
                )?;
                let records = page.records.into_iter().map(serde_json::to_value);
                Ok((records, page.next_cursor))
            },
        )?);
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
