use domain::structure::RunOwner;
use rusqlite::{params, OptionalExtension};

use crate::DbResult;

use super::{RunRepoResult, StructureRunRepo};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn owner_is_running(&self, owner: &RunOwner) -> DbResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM structure_runs AS run
                JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
                    AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
                WHERE run.case_id=?1 AND run.run_id=?2 AND run.current_attempt_id=?3
                    AND run.owner_id=?4 AND run.state='running'
                    AND attempt.owner_id=?4 AND attempt.state='running'
             )",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id
            ],
            |row| row.get(0),
        )?)
    }

    pub fn activity_is_running(
        &self,
        owner: &RunOwner,
        work_key: &str,
        definition_blake3: &str,
    ) -> DbResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (
         SELECT 1 FROM structure_run_activity_links AS link
         JOIN structure_runs AS run ON run.case_id=link.case_id AND run.run_id=link.run_id
             AND run.current_attempt_id=link.attempt_id
         JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
             AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
         JOIN structure_activities AS activity ON activity.case_id=link.case_id
             AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
         WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3 AND run.owner_id=?4
             AND link.work_key=?5 AND run.state='running' AND attempt.state='running'
             AND attempt.owner_id=?4 AND activity.state='running'
             AND activity.attempt_id=?3 AND activity.owner_id=?4
                AND activity.definition_blake3=?6)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                work_key,
                definition_blake3,
            ],
            |row| row.get(0),
        )?)
    }

    pub fn snapshot_counts(&self, owner: &RunOwner, high_water: u64) -> DbResult<(u64, u64)> {
        Ok(self.conn.query_row(
            "SELECT
            (SELECT COUNT(*) FROM structure_run_targets
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND event_sequence<=?4),
            (SELECT COUNT(*) FROM structure_run_activity_links
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND event_sequence<=?4)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                high_water
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }

    pub fn activity_receipt_definition(
        &self,
        owner: &RunOwner,
        high_water: u64,
        target: &str,
        receipt: &str,
    ) -> DbResult<Option<(String, String, String)>> {
        Ok(self.conn.query_row(
            "SELECT activity.work_key,activity.definition_blake3,definition.definition_json
             FROM structure_run_activity_links AS link
             JOIN structure_activities AS activity ON activity.case_id=link.case_id
                AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
             JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                AND definition.run_id=link.run_id AND definition.work_key=link.work_key
             WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                AND activity.attempt_id=?3 AND activity.owner_id=?4
                AND activity.target_id=?5 AND activity.output_receipt=?6
                AND activity.state='succeeded' AND link.event_sequence<=?7
             ORDER BY link.event_sequence LIMIT 1",
            params![
                owner.key.case_id, owner.key.run_id, owner.attempt_id, owner.owner_id,
                target, receipt, high_water,
            ],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).optional()?)
    }

    pub fn failed_target_count(&self, owner: &RunOwner) -> RunRepoResult<u32> {
        owner.validate()?;
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM structure_run_targets
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                AND json_extract(result_json,'$.status') NOT IN ('verified','cancelled')",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
            |row| row.get(0),
        )?)
    }
}
