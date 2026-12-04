use domain::structure::{canonical_identity_digest, RunKey, RunOwner, RunState};
use rusqlite::params;
use serde_json::Value;

use super::{
    pagination::QueryKind, storage, RunCheckpoint, RunPage, RunPageRequest, RunRepoError,
    RunRepoResult, StructureRunRepo,
};

impl StructureRunRepo<'_> {
    pub fn record_window_output_in_transaction(
        &self,
        owner: &RunOwner,
        work_key: &str,
        output: &Value,
    ) -> RunRepoResult<()> {
        self.require_transaction()?;
        self.require_owner(owner, RunState::Running)?;
        self.require_activity_link(owner, work_key)?;
        let activity = super::super::structure_activity_repo::StructureActivityRepo::new(self.conn)
            .get(&owner.key.case_id, &owner.activity_run_id()?, work_key)?
            .ok_or(RunRepoError::NotFound)?;
        if !activity.state.is_terminal() {
            return Err(RunRepoError::Invalid(
                "window output requires a terminal activity",
            ));
        }
        let json = storage::object(output)?;
        let checkpoint = RunCheckpoint {
            checkpoint_id: format!(
                "window:{}",
                canonical_identity_digest("runtime-window-output-v1", output)
                    .map_err(|_| RunRepoError::Invalid("window output identity"))?
            ),
            payload: output.clone(),
        };
        if self
            .get_checkpoint(
                &owner.key,
                &owner.attempt_id,
                work_key,
                &checkpoint.checkpoint_id,
            )?
            .is_none()
        {
            self.insert_checkpoint(owner, work_key, &checkpoint, &json)?;
        }
        Ok(())
    }

    pub fn list_window_outputs(
        &self,
        key: &RunKey,
        attempt_id: &str,
        request: RunPageRequest,
    ) -> RunRepoResult<RunPage<Value>> {
        let mut page = self.page(key, Some(attempt_id), QueryKind::WindowOutputs, request)?;
        let mut statement = self.conn.prepare(
            "SELECT event_sequence,checkpoint_json FROM structure_run_activity_checkpoints
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                AND event_sequence>?4 AND event_sequence<=?5 AND checkpoint_id LIKE 'window:%'
             ORDER BY event_sequence LIMIT ?6",
        )?;
        let mut rows = statement.query(params![
            key.case_id,
            key.run_id,
            attempt_id,
            page.after(),
            page.high_water(),
            page.query_limit()
        ])?;
        while let Some(row) = rows.next()? {
            let json: String = row.get(1)?;
            if !page.push(row.get(0)?, serde_json::from_str(&json)?, json.len())? {
                break;
            }
        }
        Ok(page.finish())
    }
}
