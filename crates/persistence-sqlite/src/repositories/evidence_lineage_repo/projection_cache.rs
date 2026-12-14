use rusqlite::Connection;
use std::sync::Arc;

use super::{
    execution_activity::ExecutionActivity, projection_execution::ExecutionBinding,
    projection_validation::ProjectionValidation, EvidenceLineageRepo, LineageRepoError,
    LineageRepoResult, ProjectionClaim, ProjectionExecutionAuthority, ProjectionIntent,
    ProjectionProgress,
};
use crate::repositories::structure_receipt_repo::StoredStructureReceipt;

pub struct ProjectionExecutionCache<'connection> {
    pub(super) connection: &'connection Connection,
    binding: ExecutionBinding,
    pub(super) claim: ProjectionClaim,
    pub(super) progress: ProjectionProgress,
    data_version: u64,
    pub(super) changes: u64,
    pub(super) validation: ProjectionValidation,
    receipt: Arc<StoredStructureReceipt>,
    activity: Arc<ExecutionActivity>,
    pub(super) manifest_sha256: String,
    receipt_key: String,
    pub(super) effects: super::projection_session::ProjectionEffects,
    pub(super) session: Option<super::projection_session::SessionPage>,
}

impl ProjectionExecutionCache<'_> {
    pub(super) fn rebase(&mut self, changes: u64, data_version: u64) {
        self.changes = changes;
        self.data_version = data_version;
        self.validation.finish(changes, true);
    }
    pub(super) fn resume<'tx, 'connection>(
        self,
        transaction: &'tx rusqlite::Transaction<'connection>,
        intent: &ProjectionIntent,
    ) -> LineageRepoResult<Option<ProjectionExecutionAuthority<'tx, 'connection>>> {
        let connection = &**transaction;
        let data_version: u64 =
            connection.pragma_query_value(None, "data_version", |row| row.get(0))?;
        Ok((std::ptr::eq(self.connection, connection)
            && intent.claim.as_ref() == Some(&self.claim)
            && intent.progress == self.progress
            && intent.manifest_sha256 == self.manifest_sha256
            && self.data_version == data_version
            && self.changes == connection.total_changes())
        .then_some(ProjectionExecutionAuthority {
            transaction,
            binding: self.binding,
            claim: self.claim,
            receipt: self.receipt,
            activity: self.activity,
            validation: self.validation,
            manifest_sha256: self.manifest_sha256,
            receipt_key: self.receipt_key,
            effects: Default::default(),
            session: None,
        }))
    }
}

impl ProjectionExecutionAuthority<'_, '_> {
    pub fn complete_page<'connection>(
        mut self,
        connection: &'connection Connection,
        claim: &ProjectionClaim,
        progress: &ProjectionProgress,
        page_count: u64,
        now_ms: u64,
        lease_ms: u32,
    ) -> LineageRepoResult<ProjectionExecutionCache<'connection>> {
        if !std::ptr::eq(connection, &**self.transaction)
            || claim != &self.claim
            || page_count == 0
            || progress.completed_items > page_count
            || (progress.cursor.is_none() != (progress.completed_items == page_count))
        {
            return Err(LineageRepoError::Binding("projection page checkpoint"));
        }
        let repository = EvidenceLineageRepo::new(connection);
        self.refresh_validation(&repository)?;
        if progress.completed_items == page_count {
            repository.finish_projection_in_transaction(
                self.transaction,
                claim,
                progress,
                now_ms,
                None,
            )?;
        } else {
            repository.checkpoint_projection_in_transaction(
                self.transaction,
                claim,
                progress,
                now_ms,
                lease_ms,
            )?;
        }
        let data_version = connection.pragma_query_value(None, "data_version", |row| row.get(0))?;
        self.validation.finish(connection.total_changes(), true);
        Ok(ProjectionExecutionCache {
            connection,
            binding: self.binding,
            claim: claim.clone(),
            progress: progress.clone(),
            data_version,
            changes: connection.total_changes(),
            validation: self.validation,
            receipt: self.receipt,
            activity: self.activity,
            manifest_sha256: self.manifest_sha256,
            receipt_key: self.receipt_key,
            effects: self.effects,
            session: self.session,
        })
    }
}
