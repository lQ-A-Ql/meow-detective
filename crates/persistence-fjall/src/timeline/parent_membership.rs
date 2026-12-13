use std::{
    ops::Bound,
    path::Path,
    sync::atomic::AtomicBool,
    time::{SystemTime, UNIX_EPOCH},
};

use super::{
    parent_workspace::{ParentWitness, ParentWorkspace},
    record_key, timestamp_sort_value, TimelineParentKind, TimelineParentMembership, TimelineRecord,
    TimelineRecordStore, OBJECT_FAMILY,
};
use crate::{
    decode_key, encode_key, instrumentation::record_scan, source_store::ensure_not_cancelled,
    FjallStorageError, KeyPart, KeyspaceName, Result, ScanDirection, SegmentLimits,
    SourceReadSnapshot,
};

struct MembershipCursor<'snapshot> {
    snapshot: &'snapshot SourceReadSnapshot,
    keyspace: KeyspaceName,
    family: &'static str,
    source: &'snapshot str,
    rows: fjall::Iter,
    current: Option<Vec<u8>>,
    end: Vec<u8>,
}

impl<'snapshot> MembershipCursor<'snapshot> {
    fn new(
        snapshot: &'snapshot SourceReadSnapshot,
        keyspace: KeyspaceName,
        family: &'static str,
        source: &'snapshot str,
        first: &str,
    ) -> Result<Self> {
        let start = encode_key(
            family,
            &[KeyPart::Text(source.into()), KeyPart::Text(first.into())],
        )?;
        let prefix = encode_key(family, &[KeyPart::Text(source.into())])?;
        let end =
            crate::scan::prefix_end(&prefix).ok_or(FjallStorageError::TimelineIndexCorrupt)?;
        let rows = snapshot.read_view(keyspace).range(
            snapshot.keyspace(keyspace),
            (Bound::Included(start), Bound::Excluded(end.clone())),
        );
        Ok(Self {
            snapshot,
            keyspace,
            family,
            source,
            rows,
            current: None,
            end,
        })
    }

    fn contains(&mut self, id: &str, control: &impl Fn() -> Result<()>) -> Result<bool> {
        let target = encode_key(
            self.family,
            &[KeyPart::Text(self.source.into()), KeyPart::Text(id.into())],
        )?;
        let mut scanned = 0;
        loop {
            control()?;
            match &self.current {
                Some(key) if *key >= target => return Ok(*key == target),
                _ => {}
            }
            if scanned == 32 {
                self.rows = self.snapshot.read_view(self.keyspace).range(
                    self.snapshot.keyspace(self.keyspace),
                    (
                        Bound::Included(target.clone()),
                        Bound::Excluded(self.end.clone()),
                    ),
                );
            }
            let Some(row) = self.rows.next() else {
                return Ok(false);
            };
            let key = row.key()?.to_vec();
            record_scan(1, key.len());
            self.current = Some(key);
            scanned += 1;
        }
    }
}

impl TimelineRecordStore {
    pub fn prepare_parent_membership(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        directory: &Path,
        limits: SegmentLimits,
        cancel: &AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> Result<TimelineParentMembership> {
        snapshot.require_database(self.source_store.database())?;
        let control = || check_control(cancel, deadline_unix_ms);
        control()?;
        let mut workspace = ParentWorkspace::create(directory)?;
        let prefix = encode_key(OBJECT_FAMILY, &[KeyPart::Text(source.into())])?;
        let mut cursor = None;
        let mut parents = None;
        let mut previous: Option<(String, TimelineParentKind)> = None;
        loop {
            control()?;
            let page = snapshot.keyset_bounded(
                KeyspaceName::TimelineIndexes,
                &prefix,
                cursor.as_deref(),
                ScanDirection::Forward,
                limits.max_records,
                usize::try_from(limits.max_bytes).map_err(|_| {
                    FjallStorageError::InvalidEnvelope(
                        "parent page bytes exceed platform range".into(),
                    )
                })?,
            )?;
            let mut witnesses = Vec::with_capacity(page.entries.len());
            for entry in page.entries {
                control()?;
                let (parent, event) = index_identity(&entry.key, source)?;
                if entry.value != record_key(source, &event)? {
                    return Err(FjallStorageError::TimelineIndexCorrupt);
                }
                let kind = match &previous {
                    Some((id, kind)) if *id == parent => *kind,
                    _ => {
                        let (files, artifacts) = match &mut parents {
                            Some(parents) => parents,
                            None => parents.insert((
                                MembershipCursor::new(
                                    snapshot,
                                    KeyspaceName::CatalogRecords,
                                    "catalog.record",
                                    source,
                                    &parent,
                                )?,
                                MembershipCursor::new(
                                    snapshot,
                                    KeyspaceName::ArtifactRecords,
                                    "artifact.record",
                                    source,
                                    &parent,
                                )?,
                            )),
                        };
                        resolve(
                            files.contains(&parent, &control)?,
                            artifacts.contains(&parent, &control)?,
                            parent == source,
                        )?
                    }
                };
                previous = Some((parent, kind));
                witnesses.push((
                    entry.value,
                    ParentWitness {
                        kind,
                        index_key: entry.key,
                    },
                ));
            }
            workspace.append(witnesses)?;
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        Ok(workspace.finish(source))
    }
}

fn check_control(cancel: &AtomicBool, deadline_unix_ms: Option<u64>) -> Result<()> {
    ensure_not_cancelled(cancel)?;
    if let Some(deadline) = deadline_unix_ms {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(std::io::Error::other)?
            .as_millis();
        if now >= u128::from(deadline) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "timeline parent preparation deadline expired",
            )
            .into());
        }
    }
    Ok(())
}

fn index_identity(key: &[u8], source: &str) -> Result<(String, String)> {
    let (family, parts) = decode_key(key)?;
    let [KeyPart::Bytes(owner), KeyPart::Bytes(parent), KeyPart::InverseU64(_), KeyPart::Bytes(event)] =
        parts.as_slice()
    else {
        return Err(FjallStorageError::TimelineIndexCorrupt);
    };
    if family != OBJECT_FAMILY
        || owner != source.as_bytes()
        || parent.is_empty()
        || event.is_empty()
    {
        return Err(FjallStorageError::TimelineIndexCorrupt);
    }
    let parent =
        String::from_utf8(parent.clone()).map_err(|_| FjallStorageError::TimelineIndexCorrupt)?;
    let event =
        String::from_utf8(event.clone()).map_err(|_| FjallStorageError::TimelineIndexCorrupt)?;
    Ok((parent, event))
}

fn resolve(file: bool, artifact: bool, source: bool) -> Result<TimelineParentKind> {
    match (file, artifact, source) {
        (true, false, _) => Ok(TimelineParentKind::File),
        (false, true, _) => Ok(TimelineParentKind::Artifact),
        (false, false, true) => Ok(TimelineParentKind::SourceRevision),
        _ => Err(FjallStorageError::TimelineIndexCorrupt),
    }
}

pub(super) fn object_index_key(record: &TimelineRecord) -> Result<Vec<u8>> {
    encode_key(
        OBJECT_FAMILY,
        &[
            KeyPart::Text(record.data_source_id.clone()),
            KeyPart::Text(record.source_object_id.clone()),
            KeyPart::InverseU64(timestamp_sort_value(record.timestamp)),
            KeyPart::Text(record.id.clone()),
        ],
    )
}
