use domain::structure::{RunKey, RunOwner, MAX_RUN_EVENT_SEQUENCE};
use rusqlite::{params, OptionalExtension};

use super::{
    pagination::QueryKind, RunEvent, RunEventRecord, RunPage, RunPageRequest, RunRepoError,
    RunRepoResult, StructureRunRepo,
};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub(super) fn event_high_water(&self, key: &RunKey) -> RunRepoResult<u64> {
        key.validate()?;
        self.conn
            .query_row(
                "SELECT event_sequence FROM structure_runs WHERE case_id=?1 AND run_id=?2",
                params![key.case_id, key.run_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(RunRepoError::NotFound)
    }

    pub(super) fn append_event(&self, owner: &RunOwner, event: &RunEvent) -> RunRepoResult<u64>
    where
        M: crate::CaseWriteMode,
    {
        let json = serde_json::to_string(event)?;
        if json.len() > 4096 {
            return Err(RunRepoError::Limit("event bytes"));
        }
        let previous: u64 = self
            .conn
            .prepare_cached(
                "SELECT event_sequence FROM structure_runs
             WHERE case_id=?1 AND run_id=?2 AND current_attempt_id=?3 AND owner_id=?4",
            )?
            .query_row(
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id
                ],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(RunRepoError::LostOwner)?;
        let sequence = previous
            .checked_add(1)
            .filter(|sequence| *sequence <= MAX_RUN_EVENT_SEQUENCE)
            .ok_or(RunRepoError::Limit("event sequence"))?;
        let updated = self
            .conn
            .prepare_cached(
                "UPDATE structure_runs SET event_sequence=?6
             WHERE case_id=?1 AND run_id=?2 AND current_attempt_id=?3 AND owner_id=?4
                AND event_sequence=?5",
            )?
            .execute(params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                previous,
                sequence
            ])?;
        if updated != 1 {
            return Err(RunRepoError::LostOwner);
        }
        self.conn.prepare_cached(
            "INSERT INTO structure_run_events(case_id,run_id,sequence,attempt_id,work_key,event_json)
             VALUES (?1,?2,?3,?4,?5,?6)",
        )?.execute(
            params![
                owner.key.case_id, owner.key.run_id, sequence, owner.attempt_id,
                event.work_key(), json,
            ],
        )?;
        Ok(sequence)
    }

    pub fn list_events(
        &self,
        key: &RunKey,
        request: RunPageRequest,
    ) -> RunRepoResult<RunPage<RunEventRecord>> {
        let mut page = self.page(key, None, QueryKind::Events, request)?;
        let mut statement = self.conn.prepare(
            "SELECT sequence,attempt_id,event_json FROM structure_run_events
             WHERE case_id=?1 AND run_id=?2 AND sequence>?3 AND sequence<=?4
             ORDER BY sequence LIMIT ?5",
        )?;
        let mut rows = statement.query(params![
            key.case_id,
            key.run_id,
            page.after(),
            page.high_water(),
            page.query_limit(),
        ])?;
        while let Some(row) = rows.next()? {
            let sequence: u64 = row.get(0)?;
            let json: String = row.get(2)?;
            let record = RunEventRecord {
                sequence,
                attempt_id: row.get(1)?,
                event: serde_json::from_str(&json)?,
            };
            if !page.push(sequence, record, json.len())? {
                break;
            }
        }
        Ok(page.finish())
    }
}
