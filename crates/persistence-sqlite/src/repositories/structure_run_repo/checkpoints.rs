use domain::structure::{RunKey, RunOwner, RunState};
use rusqlite::{params, OptionalExtension};

use super::{storage, RunCheckpoint, RunEvent, RunRepoError, RunRepoResult, StructureRunRepo};

impl StructureRunRepo<'_> {
    pub fn save_checkpoint(
        &self,
        owner: &RunOwner,
        work_key: &str,
        checkpoint: &RunCheckpoint,
    ) -> RunRepoResult<bool> {
        owner.validate()?;
        storage::label(work_key)?;
        storage::label(&checkpoint.checkpoint_id)?;
        let json = storage::object(&checkpoint.payload)?;
        let transaction = self.write()?;
        self.require_owner(owner, RunState::Running)?;
        self.require_activity_link(owner, work_key)?;
        let prior: Option<String> = self
            .conn
            .query_row(
                "SELECT checkpoint_json FROM structure_run_activity_checkpoints
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4 AND checkpoint_id=?5",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    work_key,
                    checkpoint.checkpoint_id,
                ],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(prior) = prior {
            let prior: serde_json::Value = serde_json::from_str(&prior)?;
            if prior != checkpoint.payload {
                return Err(RunRepoError::Conflict("checkpoint_id"));
            }
            transaction.commit()?;
            return Ok(false);
        }
        let active: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM structure_activities
             WHERE case_id=?1 AND run_id=?2 AND work_key=?3
                AND state IN ('pending','ready','admitted','running'))",
            params![owner.key.case_id, owner.activity_run_id()?, work_key],
            |row| row.get(0),
        )?;
        if !active {
            return Err(RunRepoError::Invalid(
                "cannot append a checkpoint to a completed activity",
            ));
        }
        let sequence = self.append_event(
            owner,
            &RunEvent::CheckpointSaved {
                work_key: work_key.into(),
                checkpoint_id: checkpoint.checkpoint_id.clone(),
            },
        )?;
        self.conn.execute(
            "INSERT INTO structure_run_activity_checkpoints(
                case_id,run_id,attempt_id,work_key,checkpoint_id,checkpoint_json,event_sequence
             ) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                work_key,
                checkpoint.checkpoint_id,
                json,
                sequence,
            ],
        )?;
        transaction.commit()?;
        Ok(true)
    }

    pub fn latest_checkpoint(
        &self,
        key: &RunKey,
        attempt_id: &str,
        work_key: &str,
    ) -> RunRepoResult<Option<RunCheckpoint>> {
        key.validate()?;
        storage::label(attempt_id)?;
        storage::label(work_key)?;
        self.checkpoint_at(
            key,
            attempt_id,
            work_key,
            domain::structure::MAX_RUN_EVENT_SEQUENCE,
        )
    }

    pub(super) fn checkpoint_at(
        &self,
        key: &RunKey,
        attempt_id: &str,
        work_key: &str,
        high_water: u64,
    ) -> RunRepoResult<Option<RunCheckpoint>> {
        let prior: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT checkpoint_id,checkpoint_json FROM structure_run_activity_checkpoints
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4 AND event_sequence<=?5
             ORDER BY event_sequence DESC LIMIT 1",
                params![key.case_id, key.run_id, attempt_id, work_key, high_water],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        prior
            .map(|(checkpoint_id, json)| {
                let payload: serde_json::Value = serde_json::from_str(&json)?;
                storage::label(&checkpoint_id)?;
                storage::object(&payload)?;
                Ok(RunCheckpoint {
                    checkpoint_id,
                    payload,
                })
            })
            .transpose()
    }
}
