use crate::{
    database::SourceReadSnapshot,
    errors::{FjallStorageError, Result},
    instrumentation::record_scan,
    keyspaces::KeyspaceName,
};
use std::ops::Bound;

pub const MAX_SCAN_PAGE_ENTRIES: usize = 8_192;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanDirection {
    Forward,
    Reverse,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotEntry {
    pub key: Vec<u8>,
    pub value: Vec<u8>,
}

pub struct BoundedScanPage {
    pub entries: Vec<SnapshotEntry>,
    pub next_cursor: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanBounds {
    pub start: Bound<Vec<u8>>,
    pub end: Bound<Vec<u8>>,
}

impl ScanBounds {
    pub fn unbounded() -> Self {
        Self {
            start: Bound::Unbounded,
            end: Bound::Unbounded,
        }
    }

    pub fn inclusive(start: impl Into<Vec<u8>>, end: impl Into<Vec<u8>>) -> Self {
        Self {
            start: Bound::Included(start.into()),
            end: Bound::Included(end.into()),
        }
    }

    pub fn exclusive(start: impl Into<Vec<u8>>, end: impl Into<Vec<u8>>) -> Self {
        Self {
            start: Bound::Excluded(start.into()),
            end: Bound::Excluded(end.into()),
        }
    }
}

impl From<(Bound<Vec<u8>>, Bound<Vec<u8>>)> for ScanBounds {
    fn from((start, end): (Bound<Vec<u8>>, Bound<Vec<u8>>)) -> Self {
        Self { start, end }
    }
}

impl SourceReadSnapshot {
    pub fn range_keyset(
        &self,
        keyspace: KeyspaceName,
        bounds: ScanBounds,
        cursor: Option<&[u8]>,
        limit: usize,
    ) -> Result<Vec<SnapshotEntry>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        if limit > MAX_SCAN_PAGE_ENTRIES {
            return Err(FjallStorageError::InvalidEnvelope(format!(
                "scan page limit exceeds {} entries",
                MAX_SCAN_PAGE_ENTRIES
            )));
        }
        let start = cursor
            .map(|cursor| Bound::Excluded(cursor.to_vec()))
            .unwrap_or(bounds.start);
        let iter = self
            .read_view(keyspace)
            .range(self.keyspace(keyspace), (start, bounds.end));
        let mut entries = Vec::with_capacity(limit);
        let mut bytes = 0usize;
        for guard in iter {
            let (key, value) = guard.into_inner()?;
            bytes += key.len() + value.len();
            entries.push(SnapshotEntry {
                key: key.to_vec(),
                value: value.to_vec(),
            });
            if entries.len() == limit {
                break;
            }
        }
        record_scan(entries.len(), bytes);
        Ok(entries)
    }

    /// Materializes at most `limit` entries of `bounds` in reverse key order.
    ///
    /// Reverse scans page from the high end of the range downwards, so `cursor`
    /// is the last key returned by the previous page and becomes an excluded
    /// upper bound; `bounds.start` remains the fixed lower bound.
    pub fn range_keyset_reverse(
        &self,
        keyspace: KeyspaceName,
        bounds: ScanBounds,
        cursor: Option<&[u8]>,
        limit: usize,
    ) -> Result<Vec<SnapshotEntry>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        if limit > MAX_SCAN_PAGE_ENTRIES {
            return Err(FjallStorageError::InvalidEnvelope(format!(
                "scan page limit exceeds {} entries",
                MAX_SCAN_PAGE_ENTRIES
            )));
        }
        let end = cursor
            .map(|cursor| Bound::Excluded(cursor.to_vec()))
            .unwrap_or(bounds.end);
        let iter = self
            .read_view(keyspace)
            .range(self.keyspace(keyspace), (bounds.start, end));
        let mut entries = Vec::with_capacity(limit);
        let mut bytes = 0usize;
        for guard in iter.rev() {
            let (key, value) = guard.into_inner()?;
            bytes += key.len() + value.len();
            entries.push(SnapshotEntry {
                key: key.to_vec(),
                value: value.to_vec(),
            });
            if entries.len() == limit {
                break;
            }
        }
        record_scan(entries.len(), bytes);
        Ok(entries)
    }

    pub fn prefix(
        &self,
        keyspace: KeyspaceName,
        prefix: &[u8],
        direction: ScanDirection,
    ) -> Result<Vec<SnapshotEntry>> {
        collect(
            self.read_view(keyspace)
                .prefix(self.keyspace(keyspace), prefix),
            direction,
        )
    }

    pub fn scan_prefix(
        &self,
        keyspace: KeyspaceName,
        prefix: &[u8],
        direction: ScanDirection,
    ) -> Result<Vec<SnapshotEntry>> {
        self.prefix(keyspace, prefix, direction)
    }

    pub fn range(
        &self,
        keyspace: KeyspaceName,
        bounds: impl Into<ScanBounds>,
        direction: ScanDirection,
    ) -> Result<Vec<SnapshotEntry>> {
        let bounds = bounds.into();
        collect(
            self.read_view(keyspace)
                .range(self.keyspace(keyspace), (bounds.start, bounds.end)),
            direction,
        )
    }

    pub fn keyset(
        &self,
        keyspace: KeyspaceName,
        prefix: &[u8],
        cursor: Option<&[u8]>,
        direction: ScanDirection,
        limit: usize,
    ) -> Result<Vec<SnapshotEntry>> {
        Ok(self
            .keyset_bounded(keyspace, prefix, cursor, direction, limit, usize::MAX)?
            .entries)
    }

    pub fn keyset_bounded(
        &self,
        keyspace: KeyspaceName,
        prefix: &[u8],
        cursor: Option<&[u8]>,
        direction: ScanDirection,
        limit: usize,
        max_bytes: usize,
    ) -> Result<BoundedScanPage> {
        if limit == 0 || max_bytes == 0 {
            return Err(FjallStorageError::InvalidEnvelope(
                "empty scan budget".into(),
            ));
        }
        if limit > MAX_SCAN_PAGE_ENTRIES {
            return Err(FjallStorageError::InvalidEnvelope(format!(
                "scan page limit exceeds {} entries",
                MAX_SCAN_PAGE_ENTRIES
            )));
        }
        if let Some(cursor) = cursor {
            if !cursor.starts_with(prefix) {
                return Err(FjallStorageError::InvalidEnvelope(
                    "keyset cursor does not match the requested prefix".to_owned(),
                ));
            }
        }
        let prefix_end = prefix_end(prefix).ok_or_else(|| {
            FjallStorageError::InvalidEnvelope("keyset prefix has no upper bound".to_owned())
        })?;
        let bounds = match (direction, cursor) {
            (ScanDirection::Forward, Some(cursor)) => ScanBounds {
                start: Bound::Excluded(cursor.to_vec()),
                end: Bound::Excluded(prefix_end),
            },
            (ScanDirection::Forward, None) => ScanBounds {
                start: Bound::Included(prefix.to_vec()),
                end: Bound::Excluded(prefix_end),
            },
            (ScanDirection::Reverse, Some(cursor)) => ScanBounds {
                start: Bound::Included(prefix.to_vec()),
                end: Bound::Excluded(cursor.to_vec()),
            },
            (ScanDirection::Reverse, None) => ScanBounds {
                start: Bound::Included(prefix.to_vec()),
                end: Bound::Excluded(prefix_end),
            },
        };
        let iter = self
            .read_view(keyspace)
            .range(self.keyspace(keyspace), (bounds.start, bounds.end));
        let mut entries = Vec::with_capacity(limit);
        let iter = match direction {
            ScanDirection::Forward => Box::new(iter) as Box<dyn Iterator<Item = fjall::Guard>>,
            ScanDirection::Reverse => Box::new(iter.rev()),
        };
        let mut bytes = 0usize;
        let mut next_cursor = None;
        for guard in iter {
            let (key, value) = guard.into_inner()?;
            let required = key.len().saturating_add(value.len());
            if required > max_bytes {
                return Err(FjallStorageError::ReadPageLimit {
                    bytes: required,
                    limit: max_bytes,
                });
            }
            if required > max_bytes - bytes {
                next_cursor = entries
                    .last()
                    .map(|entry: &SnapshotEntry| entry.key.clone());
                break;
            }
            bytes += required;
            entries.push(SnapshotEntry {
                key: key.to_vec(),
                value: value.to_vec(),
            });
            if entries.len() >= limit {
                next_cursor = entries.last().map(|entry| entry.key.clone());
                break;
            }
        }
        record_scan(entries.len(), bytes);
        Ok(BoundedScanPage {
            entries,
            next_cursor,
        })
    }

    /// Walk a prefix in key order with one snapshot iterator and borrowed entry bytes.
    /// The optional cursor is exclusive; visitors can stop by returning an error.
    pub fn visit_prefix_from<E>(
        &self,
        keyspace: KeyspaceName,
        prefix: &[u8],
        after: Option<&[u8]>,
        map_error: impl Fn(FjallStorageError) -> E,
        mut visit: impl FnMut(&[u8], &[u8]) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), E> {
        if after.is_some_and(|key| !key.starts_with(prefix)) {
            return Err(map_error(FjallStorageError::InvalidEnvelope(
                "scan cursor does not match the requested prefix".into(),
            )));
        }
        let view = self.read_view(keyspace);
        let partition = self.keyspace(keyspace);
        let entries = match after {
            Some(key) => {
                let end = prefix_end(prefix).map_or(Bound::Unbounded, Bound::Excluded);
                view.range(partition, (Bound::Excluded(key.to_vec()), end))
            }
            None => view.prefix(partition, prefix),
        };
        let (mut rows, mut bytes) = (0usize, 0usize);
        let result = (|| {
            for entry in entries {
                let (key, value) = entry
                    .into_inner()
                    .map_err(|error| map_error(error.into()))?;
                rows += 1;
                bytes += key.len() + value.len();
                visit(&key, &value)?;
            }
            Ok(())
        })();
        record_scan(rows, bytes);
        result
    }

    pub(crate) fn keyspace(&self, keyspace: KeyspaceName) -> &fjall::Keyspace {
        if crate::database::immutable_keyspace(keyspace) {
            if let Some(catalog) = &self.catalog {
                return catalog.keyspace(keyspace);
            }
        }
        self.keyspaces
            .get(&keyspace)
            .expect("configured keyspace is present")
    }
}

pub(crate) fn prefix_end(prefix: &[u8]) -> Option<Vec<u8>> {
    let mut end = prefix.to_vec();
    while let Some(last) = end.last_mut() {
        if *last == u8::MAX {
            end.pop();
        } else {
            *last += 1;
            return Some(end);
        }
    }
    None
}

fn collect(iter: fjall::Iter, direction: ScanDirection) -> Result<Vec<SnapshotEntry>> {
    let iter = match direction {
        ScanDirection::Forward => Box::new(iter) as Box<dyn Iterator<Item = fjall::Guard>>,
        ScanDirection::Reverse => Box::new(iter.rev()),
    };
    let mut bytes = 0usize;
    let entries = iter
        .map(|guard| {
            let (key, value) = guard.into_inner()?;
            bytes += key.len() + value.len();
            Ok(SnapshotEntry {
                key: key.to_vec(),
                value: value.to_vec(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    record_scan(entries.len(), bytes);
    Ok(entries)
}
