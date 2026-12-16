use super::{
    decode_record, record_key, revision_key, KeyPart, KeyspaceName, Result, ScanDirection,
    SourceReadSnapshot, TimelinePage, TimelineRecordStore, VersionedEnvelope, RECORD_FAMILY,
};
use crate::{encode_key, FjallStorageError};

impl<S: crate::read_capability::SourceRecordRead> TimelineRecordStore<S> {
    pub fn cursor_revision(&self, snapshot: &SourceReadSnapshot) -> Result<u64> {
        let key = revision_key("timeline")?;
        let Some(value) = snapshot.get(KeyspaceName::Meta, &key)? else {
            return Ok(0);
        };
        if value.len() != std::mem::size_of::<u64>() {
            return Err(FjallStorageError::InvalidEnvelope(
                "timeline revision metadata is malformed".to_owned(),
            ));
        }
        let mut bytes = [0; std::mem::size_of::<u64>()];
        bytes.copy_from_slice(&value);
        Ok(u64::from_be_bytes(bytes))
    }

    pub fn scan_by_source_bounded(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        cursor: Option<&[u8]>,
        limit: usize,
        max_bytes: usize,
    ) -> Result<TimelinePage> {
        let prefix = encode_key(RECORD_FAMILY, &[KeyPart::Text(source.to_owned())])?;
        let page = snapshot.keyset_bounded(
            KeyspaceName::TimelineRecords,
            &prefix,
            cursor,
            ScanDirection::Forward,
            limit,
            max_bytes,
        )?;
        let records = page
            .entries
            .into_iter()
            .map(|entry| decode_entry(&entry, source))
            .collect::<Result<Vec<_>>>()?;
        Ok(TimelinePage {
            records,
            next_cursor: page.next_cursor,
        })
    }

    /// Page source records in primary-key order for complete batch processing.
    pub fn scan_by_source(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        cursor: Option<&[u8]>,
        limit: usize,
    ) -> Result<TimelinePage> {
        if limit == 0 {
            return Ok(TimelinePage {
                records: Vec::new(),
                next_cursor: None,
            });
        }
        let prefix = encode_key(RECORD_FAMILY, &[KeyPart::Text(source.to_owned())])?;
        let entries = snapshot.keyset(
            KeyspaceName::TimelineRecords,
            &prefix,
            cursor,
            ScanDirection::Forward,
            limit.saturating_add(1),
        )?;
        let more = entries.len() > limit;
        let mut records = Vec::with_capacity(entries.len().min(limit));
        let mut last = None;
        for entry in entries.into_iter().take(limit) {
            records.push(decode_entry(&entry, source)?);
            last = Some(entry.key);
        }
        Ok(TimelinePage {
            records,
            next_cursor: more.then_some(last).flatten(),
        })
    }
}

fn decode_entry(entry: &crate::scan::SnapshotEntry, source: &str) -> Result<super::TimelineRecord> {
    let record = decode_record(VersionedEnvelope::decode(&entry.value)?)?;
    if record.data_source_id != source || entry.key != record_key(source, &record.id)? {
        return Err(FjallStorageError::TimelineRecordIdentityMismatch);
    }
    Ok(record)
}
