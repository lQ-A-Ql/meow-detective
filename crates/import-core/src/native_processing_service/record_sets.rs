use persistence_source::{
    fjall::{ScanDirection, SourceReadSnapshot},
    runtime::ReadOnlySourceStorageHandle,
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
) -> Result<Vec<NativeProcessingRecordSet>, NativeProcessingError> {
    let mut output = Vec::new();
    if matches!(
        request.kind,
        NativeProcessingKind::Artifacts
            | NativeProcessingKind::Email
            | NativeProcessingKind::Plugins
    ) {
        let policy = if matches!(
            request.kind,
            NativeProcessingKind::Artifacts | NativeProcessingKind::Plugins
        ) {
            request.read_runtime.plugin_policy_identity(input.platform)
        } else {
            analysis_core::analysis_service::analysis_extraction_policy_identity().to_owned()
        };
        output.push(digest_pages("artifacts", &policy, request, |cursor| {
            let page = native.artifact_list_by_source(
                snapshot,
                &input.source_id.0,
                cursor,
                ScanDirection::Forward,
                512,
            )?;
            Ok((page.records, page.next_cursor))
        })?);
    }
    if matches!(
        request.kind,
        NativeProcessingKind::Artifacts
            | NativeProcessingKind::Email
            | NativeProcessingKind::Plugins
            | NativeProcessingKind::Timeline
    ) {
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
                let records = page
                    .records
                    .into_iter()
                    .map(serde_json::to_value)
                    .collect::<Result<Vec<_>, _>>()?;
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
                Ok((page.records, page.next_cursor))
            },
        )?);
    }
    Ok(output)
}

fn digest_pages<T: serde::Serialize>(
    collection: &str,
    producer_policy: &str,
    request: &NativeProcessingRequest<'_>,
    mut fetch: impl FnMut(Option<&[u8]>) -> Result<(Vec<T>, Option<Vec<u8>>), NativeProcessingError>,
) -> Result<NativeProcessingRecordSet, NativeProcessingError> {
    let mut digest = Sha256::new();
    let mut cursor = None;
    let mut count = 0u64;
    loop {
        check_cancel(&request.cancel)?;
        let (records, next) = fetch(cursor.as_deref())?;
        for record in records {
            check_cancel(&request.cancel)?;
            let bytes = serde_json::to_vec(&record)?;
            digest.update((bytes.len() as u64).to_le_bytes());
            digest.update(bytes);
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
