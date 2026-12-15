//! Analysis generation baseline cleanup and metadata snapshot reconciliation.
//!
//! Encapsulates cross-keyspace clearing and `KeyspaceName::Meta` ownership
//! reconciliation so analysis services never manipulate raw keyspaces or
//! `WriteAction` batches directly.

use std::sync::atomic::{AtomicBool, Ordering};

use persistence_fjall::{
    decode_key, FjallStorageError, KeyspaceName, PersistMode, ScanBounds, SourceReadSnapshot,
    SourceStore, WriteAction,
};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceMetaOwnership {
    Analysis,
    Catalog,
    Publication,
}

#[derive(Debug, Error)]
pub enum AnalysisBaselineError {
    #[error("analysis baseline operation cancelled")]
    Cancelled,
    #[error("current catalog metadata differs from the analysis baseline")]
    CatalogMetadataChanged,
    #[error("analysis baseline is missing current catalog metadata")]
    MissingCatalogMetadata,
    #[error(transparent)]
    Storage(#[from] FjallStorageError),
}

pub fn classify_meta_key(key: &[u8]) -> Result<SourceMetaOwnership, FjallStorageError> {
    let (family, _) = decode_key(key)?;
    Ok(
        if family.starts_with("artifact.")
            || family.starts_with("timeline.")
            || matches!(
                family.as_str(),
                "timeline_projection_state" | "report-summary"
            )
        {
            SourceMetaOwnership::Analysis
        } else if family.starts_with("catalog.")
            || family.starts_with("physical.content.")
            || matches!(family.as_str(), "projection" | "partition_projection")
        {
            SourceMetaOwnership::Catalog
        } else {
            SourceMetaOwnership::Publication
        },
    )
}

pub fn clear_unconfirmed_analysis_outputs(
    store: &SourceStore,
    cancel: &AtomicBool,
) -> Result<(), AnalysisBaselineError> {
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
            ensure_active(cancel)?;
            let page =
                snapshot.range_keyset(keyspace, ScanBounds::unbounded(), cursor.as_deref(), 512)?;
            if page.is_empty() {
                break;
            }
            cursor = page.last().map(|entry| entry.key.clone());
            let mut actions = Vec::new();
            for entry in page {
                if keyspace != KeyspaceName::Meta
                    || classify_meta_key(&entry.key)? == SourceMetaOwnership::Analysis
                {
                    actions.push(WriteAction::Delete {
                        keyspace,
                        key: entry.key,
                    });
                }
            }
            write_batch(store, &actions)?;
        }
    }
    Ok(())
}

pub fn merge_retained_metadata(
    target: &SourceStore,
    retained: &SourceReadSnapshot,
    published: &SourceReadSnapshot,
    cancel: &AtomicBool,
) -> Result<(), AnalysisBaselineError> {
    let mut cursor = None;
    loop {
        ensure_active(cancel)?;
        let page = retained.range_keyset(
            KeyspaceName::Meta,
            ScanBounds::unbounded(),
            cursor.as_deref(),
            512,
        )?;
        if page.is_empty() {
            return Ok(());
        }
        cursor = page.last().map(|entry| entry.key.clone());
        let mut actions = Vec::new();
        for entry in page {
            let ownership = classify_meta_key(&entry.key)?;
            if ownership == SourceMetaOwnership::Analysis {
                continue;
            }
            let current = published.get(KeyspaceName::Meta, &entry.key)?;
            if current.as_ref() == Some(&entry.value) {
                continue;
            }
            if ownership == SourceMetaOwnership::Catalog {
                return Err(AnalysisBaselineError::CatalogMetadataChanged);
            }
            actions.push(match current {
                Some(value) => WriteAction::Put {
                    keyspace: KeyspaceName::Meta,
                    key: entry.key,
                    value,
                },
                None => WriteAction::Delete {
                    keyspace: KeyspaceName::Meta,
                    key: entry.key,
                },
            });
        }
        write_batch(target, &actions)?;
    }
}

pub fn merge_new_metadata(
    target: &SourceStore,
    retained: &SourceReadSnapshot,
    published: &SourceReadSnapshot,
    cancel: &AtomicBool,
) -> Result<(), AnalysisBaselineError> {
    let mut cursor = None;
    loop {
        ensure_active(cancel)?;
        let page = published.range_keyset(
            KeyspaceName::Meta,
            ScanBounds::unbounded(),
            cursor.as_deref(),
            512,
        )?;
        if page.is_empty() {
            return Ok(());
        }
        cursor = page.last().map(|entry| entry.key.clone());
        let mut actions = Vec::new();
        for entry in page {
            let ownership = classify_meta_key(&entry.key)?;
            if ownership == SourceMetaOwnership::Analysis
                || retained.get(KeyspaceName::Meta, &entry.key)?.is_some()
            {
                continue;
            }
            if ownership == SourceMetaOwnership::Catalog {
                return Err(AnalysisBaselineError::MissingCatalogMetadata);
            }
            actions.push(WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: entry.key,
                value: entry.value,
            });
        }
        write_batch(target, &actions)?;
    }
}

fn write_batch(target: &SourceStore, actions: &[WriteAction]) -> Result<(), AnalysisBaselineError> {
    if !actions.is_empty() {
        target
            .database()
            .write_batch(actions, PersistMode::Buffer)?;
    }
    Ok(())
}

fn ensure_active(cancel: &AtomicBool) -> Result<(), AnalysisBaselineError> {
    if cancel.load(Ordering::Acquire) {
        return Err(AnalysisBaselineError::Cancelled);
    }
    Ok(())
}
