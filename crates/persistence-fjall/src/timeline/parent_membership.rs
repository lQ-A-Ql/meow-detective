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
