use std::sync::atomic::AtomicBool;

use persistence_source::fjall::{
    encode_key, KeyspaceName, PersistMode, ScanBounds, SourceStore, WriteAction,
};

use crate::analysis_service::AnalysisServiceError;

pub(super) fn clear_unconfirmed(
    store: &SourceStore,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    let metadata = [
        "artifact.revision",
        "artifact.count",
        "artifact.type-count",
        "artifact.type-count-schema",
        "timeline.count",
        "timeline.count-schema",
        "timeline.meta",
        "timeline_projection_state",
        "report-summary",
    ]
    .into_iter()
    .map(|family| encode_key(family, &[]))
    .collect::<Result<Vec<_>, _>>()
    .map_err(super::clone_error)?;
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
            let actions = page
                .into_iter()
                .filter(|entry| {
                    keyspace != KeyspaceName::Meta
                        || metadata.iter().any(|prefix| entry.key.starts_with(prefix))
                })
                .map(|entry| WriteAction::Delete {
                    keyspace,
                    key: entry.key,
                })
                .collect::<Vec<_>>();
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
