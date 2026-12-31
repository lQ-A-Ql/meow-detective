use domain::structure::{RunKey, RunOwner, RunState, TargetResult};
use rusqlite::{params, OptionalExtension};

use super::{
    pagination::QueryKind, storage, RunEvent, RunPage, RunPageRequest, RunRepoError, RunRepoResult,
    StructureRunRepo,
};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn record_target(&self, owner: &RunOwner, result: &TargetResult) -> RunRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let transaction = self.write()?;
        let inserted = self.record_target_in_transaction(owner, result)?;
        transaction.commit()?;
        Ok(inserted)
    }

    /// The caller holds the input fence and aborts its transaction on any error.
    pub fn record_target_in_transaction(
        &self,
        owner: &RunOwner,
        result: &TargetResult,
    ) -> RunRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction()?;
        owner.validate()?;
        result
            .validate()
            .map_err(|_| RunRepoError::Invalid("target result"))?;
        storage::label(&result.target_id)?;
        let json = storage::encode(result)?;
        self.require_owner(owner, RunState::Running)?;
        if let Some(prior) = self.get_target(&owner.key, &owner.attempt_id, &result.target_id)? {
            if prior != *result {
                return Err(RunRepoError::Conflict("target_id"));
            }
            return Ok(false);
        }
        let sequence = self.append_event(
            owner,
            &RunEvent::TargetRecorded {
                target_id: result.target_id.clone(),
            },
        )?;
        self.conn.execute(
            "INSERT INTO structure_run_targets(
                case_id,run_id,attempt_id,target_id,result_json,event_sequence
             ) VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                result.target_id,
                json,
                sequence,
            ],
        )?;
        Ok(true)
    }

    pub fn get_target(
        &self,
        key: &RunKey,
        attempt_id: &str,
        target_id: &str,
    ) -> RunRepoResult<Option<TargetResult>> {
        key.validate()?;
        storage::label(attempt_id)?;
        storage::label(target_id)?;
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT result_json FROM structure_run_targets
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND target_id=?4",
                params![key.case_id, key.run_id, attempt_id, target_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(json.as_deref().map(serde_json::from_str).transpose()?)
    }

    pub fn list_targets(
        &self,
        key: &RunKey,
        attempt_id: &str,
        request: RunPageRequest,
    ) -> RunRepoResult<RunPage<TargetResult>> {
        let mut page = self.page(key, Some(attempt_id), QueryKind::Targets, request)?;
        let mut statement = self.conn.prepare(
            "SELECT event_sequence,result_json FROM structure_run_targets
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND event_sequence>?4 AND event_sequence<=?5
             ORDER BY event_sequence LIMIT ?6",
        )?;
        let mut rows = statement.query(params![
            key.case_id,
            key.run_id,
            attempt_id,
            page.after(),
            page.high_water(),
            page.query_limit(),
        ])?;
        while let Some(row) = rows.next()? {
            let sequence: u64 = row.get(0)?;
            let json: String = row.get(1)?;
            let target = serde_json::from_str(&json)?;
            if !page.push(sequence, target, json.len())? {
                break;
            }
        }
        Ok(page.finish())
    }
}
