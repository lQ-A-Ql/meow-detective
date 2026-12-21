use super::{TimelineRecord, TimelineRecordStore, RECORD_FAMILY};
use crate::{
    codec::{encode_key, KeyPart},
    database::{SourceReadSnapshot, WriteAction},
    errors::{FjallStorageError, Result},
    keyspaces::KeyspaceName,
    scan::ScanDirection,
};
use chrono::{DateTime, Utc};
use std::collections::HashMap;

mod histogram;
mod rebuild;
mod timeline_count_ranges;

const COUNT_FAMILY: &str = "timeline.count";
const COUNT_SCHEMA_VALUE: &[u8] = b"v3";
const HOURLY_COUNTS: &[u8] = b"v2";
const LEGACY_COUNTS: &[u8] = b"v1";

impl<S: crate::read_capability::SourceRecordRead> TimelineRecordStore<S> {
    /// Counts at most 180 exact inclusive timestamp windows against one snapshot.
    /// Complete calendar periods use rollups; partial periods scan timestamp keys.
    pub fn count_windows(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        event_type: Option<&str>,
        windows: &[std::ops::RangeInclusive<DateTime<Utc>>],
    ) -> Result<Vec<u64>> {
        if windows.len() > 180 {
            return Err(FjallStorageError::InvalidEnvelope(
                "timeline count request exceeds 180 windows".to_owned(),
            ));
        }
        let total = self.count_by_time_and_type(snapshot, source_id, event_type, None, None)?;
        let schema = count_schema(snapshot, source_id)?;
        if total > 0 && schema > 0 && histogram::ordered_whole_seconds(windows) {
            return histogram::count(snapshot, source_id, event_type, windows, schema);
        }
        windows
            .iter()
            .map(|window| {
                if total == 0 || window.is_empty() {
                    return Ok(0);
                }
                if window.start().timestamp_subsec_nanos() == 0
                    && window.end().timestamp_subsec_nanos() == 999_999_999
                {
                    timeline_count_ranges::count_indexed_interval(
                        snapshot,
                        source_id,
                        event_type,
                        *window.start(),
                        *window.end(),
                    )
                } else {
                    timeline_count_ranges::count_interval(
                        snapshot,
                        source_id,
                        event_type,
                        *window.start(),
                        *window.end(),
                    )
                }
            })
            .collect()
    }

    pub fn count_by_time(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        start: Option<DateTime<Utc>>,
        end: Option<DateTime<Utc>>,
    ) -> Result<u64> {
        self.count_by_time_and_type(snapshot, source_id, None, start, end)
    }

    pub fn count_by_type(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        event_type: &str,
        start: Option<DateTime<Utc>>,
        end: Option<DateTime<Utc>>,
    ) -> Result<u64> {
        self.count_by_time_and_type(snapshot, source_id, Some(event_type), start, end)
    }

    pub fn counts_ready(&self, snapshot: &SourceReadSnapshot, source_id: &str) -> Result<bool> {
        counts_ready(snapshot, source_id)
    }

    fn count_by_time_and_type(
        &self,
        snapshot: &SourceReadSnapshot,
        source_id: &str,
        event_type: Option<&str>,
        start: Option<DateTime<Utc>>,
        end: Option<DateTime<Utc>>,
    ) -> Result<u64> {
        if start.zip(end).is_some_and(|(a, b)| a > b) {
            return Ok(0);
        }
        if !counts_ready(snapshot, source_id)? {
            let prefix = encode_key(RECORD_FAMILY, &[KeyPart::Text(source_id.to_owned())])?;
            let empty = snapshot
                .keyset(
                    KeyspaceName::TimelineRecords,
                    &prefix,
                    None,
                    ScanDirection::Forward,
                    1,
                )?
                .is_empty();
            if empty {
                return Ok(0);
            }
            return Err(FjallStorageError::TimelineIndexCorrupt);
        }
        let total = read_count(snapshot, source_id, event_type, "total")?;
        if total == 0 || (start.is_none() && end.is_none()) {
            return Ok(total);
        }
        let start = match start {
            Some(v) => v,
            None => timeline_count_ranges::edge_timestamp_for_count(
                snapshot,
                source_id,
                event_type,
                ScanDirection::Reverse,
            )?
            .ok_or(FjallStorageError::TimelineIndexCorrupt)?,
        };
        let end = match end {
            Some(v) => v,
            None => timeline_count_ranges::edge_timestamp_for_count(
                snapshot,
                source_id,
                event_type,
                ScanDirection::Forward,
            )?
            .ok_or(FjallStorageError::TimelineIndexCorrupt)?,
        };
        if start > end {
            return Ok(0);
        }
        timeline_count_ranges::count_interval(snapshot, source_id, event_type, start, end)
    }
}

pub(super) fn count_write_policy(
    snapshot: &SourceReadSnapshot,
    source_id: &str,
) -> Result<(bool, bool)> {
    if counts_ready(snapshot, source_id)? {
        return Ok((true, false));
    }
    let prefix = encode_key(RECORD_FAMILY, &[KeyPart::Text(source_id.to_owned())])?;
    let empty = snapshot
        .keyset(
            KeyspaceName::TimelineRecords,
            &prefix,
            None,
            ScanDirection::Forward,
            1,
        )?
        .is_empty();
    Ok((empty, empty))
}
pub(super) fn counts_ready(snapshot: &SourceReadSnapshot, source_id: &str) -> Result<bool> {
    let key = count_schema_marker_key(source_id)?;
    let Some(value) = snapshot.get(KeyspaceName::Meta, &key)? else {
        return Ok(false);
    };
    if value == COUNT_SCHEMA_VALUE || value == HOURLY_COUNTS || value == LEGACY_COUNTS {
        Ok(true)
    } else {
        Err(FjallStorageError::InvalidEnvelope(
            "timeline count schema marker is malformed".to_owned(),
        ))
    }
}
pub(super) fn has_hourly_counts(snapshot: &SourceReadSnapshot, source_id: &str) -> Result<bool> {
    Ok(count_schema(snapshot, source_id)? >= 2)
}
fn count_schema(snapshot: &SourceReadSnapshot, source_id: &str) -> Result<u8> {
    match snapshot
        .get(KeyspaceName::Meta, &count_schema_marker_key(source_id)?)?
        .as_deref()
    {
        Some(b"v1") => Ok(1),
        Some(b"v2") => Ok(2),
        Some(b"v3") => Ok(3),
        None => Ok(0),
        Some(_) => Err(FjallStorageError::InvalidEnvelope(
            "timeline count schema marker is malformed".into(),
        )),
    }
}
pub(super) fn count_schema_marker_action(source_id: &str) -> Result<WriteAction> {
    Ok(WriteAction::Put {
        keyspace: KeyspaceName::Meta,
        key: count_schema_marker_key(source_id)?,
        value: COUNT_SCHEMA_VALUE.to_vec(),
    })
}

pub(super) fn count_schema_marker_key(source_id: &str) -> Result<Vec<u8>> {
    encode_key(
        "timeline.count-schema",
        &[KeyPart::Text(source_id.to_owned())],
    )
}
pub(super) fn adjust_count_deltas(
    deltas: &mut HashMap<Vec<u8>, i64>,
    record: &TimelineRecord,
    amount: i64,
) -> Result<()> {
    for key in count_keys(record)? {
        let delta = deltas.entry(key).or_default();
        *delta = delta.checked_add(amount).ok_or_else(|| {
            FjallStorageError::InvalidEnvelope("timeline count delta overflowed".to_owned())
        })?;
    }
    Ok(())
}
pub(super) fn append_count_actions(
    snapshot: &SourceReadSnapshot,
    actions: &mut Vec<WriteAction>,
    deltas: HashMap<Vec<u8>, i64>,
) -> Result<()> {
    let mut schemas = HashMap::<String, u8>::new();
    for (key, delta) in deltas {
        if delta == 0 {
            continue;
        }
        let (_, parts) = crate::decode_key(&key)?;
        if let [KeyPart::Bytes(source), KeyPart::Bytes(scope), _, KeyPart::Bytes(period)] =
            parts.as_slice()
        {
            if scope == b"types" || period.starts_with(b"hour:") || period.starts_with(b"minute:") {
                let source = std::str::from_utf8(source)
                    .map_err(|_| FjallStorageError::TimelineIndexCorrupt)?;
                let version = if let Some(version) = schemas.get(source) {
                    *version
                } else {
                    let version = match count_schema(snapshot, source)? {
                        // The first write installs the new marker in this same transaction.
                        0 => 3,
                        existing => existing,
                    };
                    schemas.insert(source.to_owned(), version);
                    version
                };
                if (scope == b"types" && version < 2)
                    || (period.starts_with(b"hour:") && version < 2)
                    || (period.starts_with(b"minute:") && version < 3)
                {
                    continue;
                }
            }
        }
        let current = match snapshot.get(KeyspaceName::TimelineIndexes, &key)? {
            Some(value) if value.len() == 8 => {
                u64::from_be_bytes(value.as_slice().try_into().expect("count is 8 bytes"))
            }
            Some(_) => return Err(FjallStorageError::TimelineIndexCorrupt),
            None => 0,
        };
        let next = if delta > 0 {
            current.checked_add(delta as u64)
        } else {
            current.checked_sub(delta.unsigned_abs())
        }
        .ok_or_else(|| {
            FjallStorageError::InvalidEnvelope("timeline count index underflowed".to_owned())
        })?;
        actions.push(if next == 0 {
            WriteAction::Delete {
                keyspace: KeyspaceName::TimelineIndexes,
                key,
            }
        } else {
            WriteAction::Put {
                keyspace: KeyspaceName::TimelineIndexes,
                key,
                value: next.to_be_bytes().to_vec(),
            }
        });
    }
    Ok(())
}
fn count_keys(record: &TimelineRecord) -> Result<[Vec<u8>; 13]> {
    let year = format!("year:{}", record.timestamp.format("%Y"));
    let month = format!("month:{}", record.timestamp.format("%Y-%m"));
    let day = format!("day:{}", record.timestamp.format("%Y-%m-%d"));
    let hour = format!("hour:{}", record.timestamp.format("%Y-%m-%dT%H"));
    let minute = format!("minute:{}", record.timestamp.format("%Y-%m-%dT%H:%M"));
    Ok([
        counter_key(&record.data_source_id, "all", "", "total")?,
        counter_key(&record.data_source_id, "type", &record.event_type, "total")?,
        counter_key(&record.data_source_id, "all", "", &year)?,
        counter_key(&record.data_source_id, "type", &record.event_type, &year)?,
        counter_key(&record.data_source_id, "all", "", &month)?,
        counter_key(&record.data_source_id, "type", &record.event_type, &month)?,
        counter_key(&record.data_source_id, "all", "", &day)?,
        counter_key(&record.data_source_id, "type", &record.event_type, &day)?,
        counter_key(&record.data_source_id, "types", &record.event_type, "total")?,
        counter_key(&record.data_source_id, "all", "", &hour)?,
        counter_key(&record.data_source_id, "type", &record.event_type, &hour)?,
        counter_key(&record.data_source_id, "all", "", &minute)?,
        counter_key(&record.data_source_id, "type", &record.event_type, &minute)?,
    ])
}
pub(super) fn counter_key(
    source_id: &str,
    scope: &str,
    event_type: &str,
    period: &str,
) -> Result<Vec<u8>> {
    encode_key(
        COUNT_FAMILY,
        &[
            KeyPart::Text(source_id.to_owned()),
            KeyPart::Text(scope.to_owned()),
            KeyPart::Text(event_type.to_owned()),
            KeyPart::Text(period.to_owned()),
        ],
    )
}
pub(super) fn read_count(
    snapshot: &SourceReadSnapshot,
    source_id: &str,
    event_type: Option<&str>,
    period: &str,
) -> Result<u64> {
    let (scope, kind) = event_type.map_or(("all", ""), |kind| ("type", kind));
    let Some(value) = snapshot.get(
        KeyspaceName::TimelineIndexes,
        &counter_key(source_id, scope, kind, period)?,
    )?
    else {
        return Ok(0);
    };
    if value.len() != 8 {
        return Err(FjallStorageError::TimelineIndexCorrupt);
    }
    Ok(u64::from_be_bytes(
        value.as_slice().try_into().expect("count is 8 bytes"),
    ))
}
