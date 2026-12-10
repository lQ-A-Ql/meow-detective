use std::sync::atomic::AtomicBool;

use persistence_source::fjall::{KeyspaceName, PersistMode, ScanBounds, SourceStore, WriteAction};

use crate::analysis_service::AnalysisServiceError;

pub(super) fn clear_unconfirmed(
    store: &SourceStore,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    for keyspace in [
        KeyspaceName::ArtifactRecords,
        KeyspaceName::ArtifactIndexes,
        KeyspaceName::TimelineRecords,
        KeyspaceName::TimelineIndexes,
        KeyspaceName::Meta,
    ] {
        let snapshot = store.database().read_snapshot();
        let mut cursor = None;
        loop {
            crate::analysis_service::cancellation::ensure_not_cancelled(cancel)?;
            let page = snapshot
                .range_keyset(keyspace, ScanBounds::unbounded(), cursor.as_deref(), 512)
                .map_err(super::clone_error)?;
            if page.is_empty() {
                break;
            }
            cursor = page.last().map(|entry| entry.key.clone());
            let mut actions = Vec::new();
            for entry in page {
                if keyspace != KeyspaceName::Meta
                    || super::metadata::kind(&entry.key)? == super::metadata::MetadataKind::Analysis
                {
                    actions.push(WriteAction::Delete {
                        keyspace,
                        key: entry.key,
                    });
                }
            }
            if !actions.is_empty() {
                store
                    .database()
                    .write_batch(&actions, PersistMode::Buffer)
                    .map_err(super::clone_error)?;
            }
        }
    }
    Ok(())
}
