use rusqlite::Connection;

use super::{
    projection_execution::ExecutionBinding, projection_validation::ProjectionValidation,
    EvidenceLineageRepo, LineageRepoError, LineageRepoResult, ProjectionClaim,
    ProjectionExecutionAuthority, ProjectionIntent, ProjectionProgress,
};

pub struct ProjectionExecutionCache<'connection> {
    connection: &'connection Connection,
    binding: ExecutionBinding,
    claim: ProjectionClaim,
    progress: ProjectionProgress,
    data_version: u64,
    changes: u64,
    validation: ProjectionValidation,
}

impl ProjectionExecutionCache<'_> {
    pub(super) fn resume(
        self,
        connection: &Connection,
        binding: &ExecutionBinding,
        intent: &ProjectionIntent,
    ) -> LineageRepoResult<Option<ProjectionValidation>> {
        let data_version: u64 =
            connection.pragma_query_value(None, "data_version", |row| row.get(0))?;
        Ok((std::ptr::eq(self.connection, connection)
            && self.binding == *binding
            && intent.claim.as_ref() == Some(&self.claim)
            && intent.progress == self.progress
            && self.data_version == data_version
            && self.changes == connection.total_changes())
        .then_some(self.validation))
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
        })
    }
}
