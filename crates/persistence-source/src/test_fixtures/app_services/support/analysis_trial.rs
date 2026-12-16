//! Fresh native analysis generations for independent extraction timing trials.

use crate::{
    repositories::{
        analysis_scan_repo::ANALYSIS_SCAN_REVISION_KEY, source_meta_repo::SourceMetaRepo,
    },
    SourceWriteSession,
};
use persistence_sqlite::{DbError, DbResult};
use std::{path::PathBuf, sync::atomic::AtomicBool};

struct PendingReset {
    path: PathBuf,
    published: bool,
}
impl Drop for PendingReset {
    fn drop(&mut self) {
        if self.published || !self.path.exists() {
            return;
        }
        match crate::runtime::close_source_store_at_path(&self.path) {
            Ok(Some(close_guard)) => {
                if let Err(error) = std::fs::remove_dir_all(&self.path) {
                    tracing::warn!(%error, "unbound analysis trial fixture cleanup failed");
                }
                drop(close_guard);
            }
            Ok(None) => tracing::warn!("unbound analysis trial fixture remains borrowed"),
            Err(error) => tracing::warn!(%error, "unbound analysis trial fixture close failed"),
        }
    }
}

fn storage_error(error: impl std::fmt::Display) -> DbError {
    DbError::System(error.to_string())
}

/// Keep immutable input data and historical generations while clearing derived trial outputs.
pub fn reset_analysis_trial(session: &mut SourceWriteSession) -> DbResult<()> {
    let source = session
        .source_id()?
        .ok_or_else(|| DbError::System("analysis trial source identity missing".into()))?;
    let current = crate::runtime::require_source_store(session)?;
    let parent_name = session.generation_name()?;
    let sequence = current.catalog_update_sequence().map_err(storage_error)?;
    let name = format!("source.fjall.build.analysis-{}", uuid::Uuid::new_v4());
    let path = current
        .path()
        .parent()
        .ok_or_else(|| DbError::System("analysis trial generation parent missing".into()))?
        .join(&name);
    let mut pending = PendingReset {
        path: path.clone(),
        published: false,
    };
    let cancel = AtomicBool::new(false);
    let (target, verified) = crate::store::generation::clone_verified_generation_from_read_default(
        &current,
        &current.read_snapshot(),
        &source,
        &path,
        &cancel,
        |_| {},
    )
    .map_err(storage_error)?;
    crate::store::analysis_baseline::clear_unconfirmed_analysis_outputs(&target, &cancel)
        .map_err(storage_error)?;
    clear_linux_summary_cache(&target)?;
    target
        .database()
        .persist(crate::store::PersistMode::SyncAll)
        .map_err(storage_error)?;
    verified
        .seal(&target, "fixture-analysis-trial-reset", &cancel)
        .map_err(storage_error)?;
    let catalog_fence = current
        .catalog_update_fence(sequence)
        .map_err(storage_error)?;
    session.with_immediate_tx(|tx| -> DbResult<()> {
        tx.bind_generation_if_current(&parent_name, &name)?;
        crate::test_fixtures::clear_analysis_candidate_scan_checkpoints(tx)?;
        SourceMetaRepo::new(tx).bump_revision(ANALYSIS_SCAN_REVISION_KEY)?;
        Ok(())
    })?;
    pending.published = true;
    drop(catalog_fence);
    drop(target);
    Ok(())
}

fn clear_linux_summary_cache(target: &crate::store::SourceStore) -> DbResult<()> {
    use crate::store::test_fixtures::{decode_key, KeyspaceName, ScanBounds, WriteAction};
    let snapshot = target.database().read_snapshot();
    let mut cursor = None;
    loop {
        let page = snapshot
            .range_keyset(
                KeyspaceName::Meta,
                ScanBounds::unbounded(),
                cursor.as_deref(),
                512,
            )
            .map_err(storage_error)?;
        if page.is_empty() {
            return Ok(());
        }
        cursor = page.last().map(|entry| entry.key.clone());
        let mut actions = Vec::new();
        for entry in page {
            if decode_key(&entry.key).map_err(storage_error)?.0 == "linux.summary" {
                actions.push(WriteAction::Delete {
                    keyspace: KeyspaceName::Meta,
                    key: entry.key,
                });
            }
        }
        if !actions.is_empty() {
            target
                .database()
                .write_batch(&actions, crate::store::PersistMode::SyncAll)
                .map_err(storage_error)?;
        }
    }
}
