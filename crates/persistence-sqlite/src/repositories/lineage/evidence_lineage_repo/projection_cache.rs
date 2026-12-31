use std::sync::Arc;

use super::{
    execution_activity::ExecutionActivity, projection_execution::ExecutionBinding,
    projection_validation::ProjectionValidation, EvidenceLineageRepo, LineageRepoError,
    LineageRepoResult, ProjectionClaim, ProjectionExecutionAuthority, ProjectionIntent,
    ProjectionProgress,
};
use crate::repositories::structure_receipt_repo::StoredStructureReceipt;

pub struct ProjectionExecutionCache {
    pub(super) owner_identity: u64,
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

impl ProjectionExecutionCache {
    pub(super) fn rebase(&mut self, changes: u64, data_version: u64) {
        self.changes = changes;
        self.data_version = data_version;
        self.validation.finish(changes, true);
    }
    pub(super) fn resume<'tx, 'connection>(
        self,
        transaction: &'tx rusqlite::Transaction<'connection>,
        owner_identity: u64,
        intent: &ProjectionIntent,
        admitted_ms: u64,
    ) -> LineageRepoResult<Option<ProjectionExecutionAuthority<'tx, 'connection>>> {
        let connection = &**transaction;
        let data_version: u64 =
            connection.pragma_query_value(None, "data_version", |row| row.get(0))?;
        Ok((self.owner_identity == owner_identity
            && intent.claim.as_ref() == Some(&self.claim)
            && intent.progress == self.progress
            && intent.manifest_sha256 == self.manifest_sha256
            && self.data_version == data_version
            && self.changes == connection.total_changes())
        .then_some(ProjectionExecutionAuthority {
            transaction,
            owner_identity,
            binding: self.binding,
            claim: self.claim,
            admitted_ms,
            archive_registered: false,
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
    pub fn complete_page(
        mut self,
        transaction: &crate::CaseWriteTx<'_>,
        claim: &ProjectionClaim,
        progress: &ProjectionProgress,
        page_count: u64,
        now_ms: u64,
        lease_ms: u32,
    ) -> LineageRepoResult<ProjectionExecutionCache> {
        let connection = crate::session::write_conn(transaction);
        if self.effects.incomplete_write {
            return Err(LineageRepoError::Binding(
                "partial projection write must roll back",
            ));
        }
        if transaction.owner_identity() != self.owner_identity
            || !std::ptr::eq(transaction.transaction(), self.transaction)
            || claim != &self.claim
            || page_count == 0
            || progress.completed_items > page_count
            || (self.archive_registered && progress.completed_items != page_count)
            || (progress.cursor.is_none() != (progress.completed_items == page_count))
        {
            return Err(LineageRepoError::Binding("projection page checkpoint"));
        }
        let repository = EvidenceLineageRepo::<crate::ReadWrite>::from_conn(connection);
        self.refresh_validation(&repository)?;
        if progress.completed_items == page_count {
            repository.finish_projection_in_transaction_raw(
                self.transaction,
                claim,
                progress,
                // Registration and completion hold the same IMMEDIATE writer.
                // The checked owner cannot be replaced between them.
                if self.archive_registered {
                    self.admitted_ms
                } else {
                    now_ms
                },
                None,
            )?;
        } else {
            repository.checkpoint_projection_in_transaction_raw(
                self.transaction,
                claim,
                progress,
                now_ms,
                lease_ms,
            )?;
        }
        let data_version = connection.pragma_query_value(None, "data_version", |row| row.get(0))?;
        self.validation.finish(connection.total_changes(), true);
        self.validation.finish_timing();
        Ok(ProjectionExecutionCache {
            owner_identity: self.owner_identity,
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
