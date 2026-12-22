use serde::{Deserialize, Serialize};

use super::{TimelineRecord, TimelineRecordStore};
use crate::{FjallStorageError, KeyspaceName, Result, SourceReadSnapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimelineParentKind {
    File,
    Artifact,
    SourceRevision,
}

impl TimelineRecordStore {
    /// Validate a bounded timeline page without opening a point lookup per file.
    pub fn require_page_parents(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        records: &[TimelineRecord],
    ) -> Result<()> {
        snapshot.require_database(self.source_store.database())?;
        let mut file_ids = Vec::new();
        for record in records {
            if record.data_source_id != source {
                return Err(FjallStorageError::TimelineRecordIdentityMismatch);
            }
            if record.parent_kind == TimelineParentKind::File {
                file_ids.push(record.source_object_id.as_str());
            } else {
                self.require_parent(snapshot, record)?;
            }
        }
        // Catalog record keys share the encoded source prefix followed by raw ID bytes.
        file_ids.sort_unstable();
        file_ids.dedup();
        let mut cursor = None;
        for id in file_ids {
            let target = crate::catalog::record_key(source, id)?;
            require_catalog_key(snapshot, &mut cursor, target)?;
        }
        Ok(())
    }

    pub fn require_parent(
        &self,
        snapshot: &SourceReadSnapshot,
        record: &TimelineRecord,
    ) -> Result<()> {
        snapshot.require_database(self.source_store.database())?;
        let source = &record.data_source_id;
        let parent = &record.source_object_id;
        let exists = match record.parent_kind {
            TimelineParentKind::File => snapshot.contains_key(
                KeyspaceName::CatalogRecords,
                &crate::catalog::record_key(source, parent)?,
            )?,
            TimelineParentKind::Artifact => snapshot.contains_key(
                KeyspaceName::ArtifactRecords,
                &crate::artifact::record_key(source, parent)?,
            )?,
            TimelineParentKind::SourceRevision => source == parent,
        };
        if !exists {
            return Err(FjallStorageError::TimelineIndexCorrupt);
        }
        Ok(())
    }
}

fn require_catalog_key(
    snapshot: &SourceReadSnapshot,
    cursor: &mut Option<fjall::Iter>,
    target: Vec<u8>,
) -> Result<()> {
    const MAX_SKIPPED_KEYS: usize = 64;
    for entry in cursor.iter_mut().flatten().take(MAX_SKIPPED_KEYS) {
        let key = entry.key()?;
        match key.as_ref().cmp(target.as_slice()) {
            std::cmp::Ordering::Less => continue,
            std::cmp::Ordering::Equal => return Ok(()),
            std::cmp::Ordering::Greater => return Err(FjallStorageError::TimelineIndexCorrupt),
        }
    }
    // Seek directly after a sparse gap; do not scan unrelated catalog rows.
    let space = KeyspaceName::CatalogRecords;
    let mut next = snapshot
        .read_view(space)
        .range(snapshot.keyspace(space), target.clone()..);
    if let Some(entry) = next.next() {
        if entry.key()?.as_ref() == target.as_slice() {
            *cursor = Some(next);
            return Ok(());
        }
    }
    Err(FjallStorageError::TimelineIndexCorrupt)
}
