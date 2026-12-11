use std::sync::{atomic::AtomicBool, Arc, RwLockWriteGuard};

use persistence_source::fjall::{
    decode_key, KeyspaceName, PersistMode, ScanBounds, SourceReadSnapshot, SourceStore, WriteAction,
};
use source_kernel::source_runtime::read_scope::SourceReadScope;

use super::{clone_error, AnalysisServiceError};
use crate::analysis_service::ensure_not_cancelled;

#[cfg(test)]
#[path = "../../../../tests/unit/analysis_service/extraction/native_output_metadata.rs"]
mod tests;

#[derive(PartialEq, Eq)]
pub(super) enum MetadataKind {
    Analysis,
    Catalog,
    Publication,
}

pub(super) struct MetadataPublication {
    source: Arc<SourceStore>,
    sequence: u64,
}

impl MetadataPublication {
    pub(super) fn generation_name(&self) -> Result<&str, AnalysisServiceError> {
        self.source
            .database()
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                AnalysisServiceError::InvalidInput("source generation name is invalid".into())
            })
    }

    pub(super) fn capture(
        source: Arc<SourceStore>,
    ) -> Result<(Self, SourceReadSnapshot), AnalysisServiceError> {
        let sequence = source.catalog_update_sequence().map_err(clone_error)?;
        let fence = source.catalog_update_fence(sequence).map_err(clone_error)?;
        let snapshot = source.database().read_snapshot();
        drop(fence);
        Ok((Self { source, sequence }, snapshot))
    }

    pub(super) fn fence(&self) -> Result<RwLockWriteGuard<'_, ()>, AnalysisServiceError> {
        self.source
            .catalog_update_fence(self.sequence)
            .map_err(|error| match error {
                persistence_source::fjall::FjallStorageError::WriteConflict => {
                    AnalysisServiceError::InvalidInput(
                        "source metadata changed after the analysis snapshot".into(),
                    )
                }
                error => clone_error(error),
            })
    }
}

pub(super) fn kind(key: &[u8]) -> Result<MetadataKind, AnalysisServiceError> {
    let (family, _) = decode_key(key).map_err(clone_error)?;
    Ok(
        if family.starts_with("artifact.")
            || family.starts_with("timeline.")
            || matches!(
                family.as_str(),
                "timeline_projection_state" | "report-summary"
            )
        {
            MetadataKind::Analysis
        } else if family.starts_with("catalog.")
            || family.starts_with("physical.content.")
            || matches!(family.as_str(), "projection" | "partition_projection")
        {
            MetadataKind::Catalog
        } else {
            MetadataKind::Publication
        },
    )
}

pub(super) fn capture_current(
    connection: &rusqlite::Connection,
    scope: &SourceReadScope,
    cancel: &AtomicBool,
) -> Result<(MetadataPublication, SourceReadSnapshot), AnalysisServiceError> {
    ensure_not_cancelled(cancel)?;
    scope.validate_full()?;
    let source = &scope.source().source_id;
    let current = persistence_source::runtime::require_source_store(connection)?;
    let manifest = persistence_source::fjall::read_source_generation_manifest(&current, source)
        .map_err(clone_error)?;
    let catalog_identity =
        serde_json::json!({"immutable":manifest.immutable_data_digest}).to_string();
    if catalog_identity != scope.generation_identity() {
        return Err(AnalysisServiceError::InvalidInput(
            "current metadata belongs to another catalog".into(),
        ));
    }
    MetadataPublication::capture(current)
}

pub(super) fn merge_snapshot(
    scope: &SourceReadScope,
    target: &SourceStore,
    published: &SourceReadSnapshot,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    let retained = target.database().read_snapshot();
    merge_retained(target, &retained, published, cancel)?;
    merge_new(target, &retained, published, cancel)?;
    ensure_not_cancelled(cancel)?;
    scope.validate_full()?;
    Ok(())
}

fn merge_retained(
    target: &SourceStore,
    retained: &SourceReadSnapshot,
    published: &SourceReadSnapshot,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    let mut cursor = None;
    loop {
        ensure_not_cancelled(cancel)?;
        let page = retained
            .range_keyset(
                KeyspaceName::Meta,
                ScanBounds::unbounded(),
                cursor.as_deref(),
                512,
            )
            .map_err(clone_error)?;
        if page.is_empty() {
            return Ok(());
        }
        cursor = page.last().map(|entry| entry.key.clone());
        let mut actions = Vec::new();
        for entry in page {
            let ownership = kind(&entry.key)?;
            if ownership == MetadataKind::Analysis {
                continue;
            }
            let current = published
                .get(KeyspaceName::Meta, &entry.key)
                .map_err(clone_error)?;
            if current.as_ref() == Some(&entry.value) {
                continue;
            }
            if ownership == MetadataKind::Catalog {
                return Err(AnalysisServiceError::InvalidInput(
                    "current catalog metadata differs from the analysis baseline".into(),
                ));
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
        write(target, &actions)?;
    }
}

fn merge_new(
    target: &SourceStore,
    retained: &SourceReadSnapshot,
    published: &SourceReadSnapshot,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    let mut cursor = None;
    loop {
        ensure_not_cancelled(cancel)?;
        let page = published
            .range_keyset(
                KeyspaceName::Meta,
                ScanBounds::unbounded(),
                cursor.as_deref(),
                512,
            )
            .map_err(clone_error)?;
        if page.is_empty() {
            return Ok(());
        }
        cursor = page.last().map(|entry| entry.key.clone());
        let mut actions = Vec::new();
        for entry in page {
            let ownership = kind(&entry.key)?;
            if ownership == MetadataKind::Analysis
                || retained
                    .get(KeyspaceName::Meta, &entry.key)
                    .map_err(clone_error)?
                    .is_some()
            {
                continue;
            }
            if ownership == MetadataKind::Catalog {
                return Err(AnalysisServiceError::InvalidInput(
                    "analysis baseline is missing current catalog metadata".into(),
                ));
            }
            actions.push(WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: entry.key,
                value: entry.value,
            });
        }
        write(target, &actions)?;
    }
}

fn write(target: &SourceStore, actions: &[WriteAction]) -> Result<(), AnalysisServiceError> {
    if !actions.is_empty() {
        target
            .database()
            .write_batch(actions, PersistMode::Buffer)
            .map_err(clone_error)?;
    }
    Ok(())
}
