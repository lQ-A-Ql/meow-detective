use domain::structure::{ActivityState, RunKey};
use rusqlite::{params, OptionalExtension};

use super::super::structure_activity_repo::StructureActivityRepo;
use super::{
    pagination::QueryKind, RunActivity, RunActivityRegistration, RunEvent, RunPage, RunPageRequest,
    RunRepoError, RunRepoResult, StructureRunRepo,
};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn analysis_input_work(
        &self,
        owner: &domain::structure::RunOwner,
        ordinal: u32,
        anchor_id: &str,
    ) -> RunRepoResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT link.work_key FROM structure_run_activity_links AS link
                 JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                    AND definition.run_id=link.run_id AND definition.work_key=link.work_key
                 WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                    AND json_extract(definition.definition_json,'$.work.adapterId')='layer-analysis-inputs'
                    AND json_extract(definition.definition_json,'$.work.operationId')='bind-guest-analysis-inputs'
                    AND json_extract(definition.definition_json,'$.parameters.guestPage.ordinal')=?4
                    AND json_extract(definition.definition_json,'$.parameters.input.id')=?5",
                rusqlite::params![owner.key.case_id, owner.key.run_id, owner.attempt_id, ordinal, anchor_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn get_activity(
        &self,
        key: &RunKey,
        attempt_id: &str,
        work_key: &str,
    ) -> RunRepoResult<Option<RunActivity>> {
        let high_water = self.event_high_water(key)?;
        self.get_attempt(key, attempt_id)?
            .ok_or(RunRepoError::NotFound)?;
        let binding: Option<(String, String)> = self.conn.query_row(
            "SELECT link.activity_run_id,definition.definition_json
             FROM structure_run_activity_links AS link
             JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                AND definition.run_id=link.run_id AND definition.work_key=link.work_key
             WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3 AND link.work_key=?4",
            params![key.case_id, key.run_id, attempt_id, work_key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?;
        binding
            .map(|(activity_run_id, json)| {
                self.activity_at(
                    key,
                    attempt_id,
                    &activity_run_id,
                    work_key,
                    &json,
                    high_water,
                )
            })
            .transpose()
    }

    pub fn list_activities(
        &self,
        key: &RunKey,
        attempt_id: &str,
        request: RunPageRequest,
    ) -> RunRepoResult<RunPage<RunActivity>> {
        let mut page = self.page(key, Some(attempt_id), QueryKind::Activities, request)?;
        let mut statement = self.conn.prepare(
            "SELECT link.event_sequence,link.activity_run_id,link.work_key,definition.definition_json
             FROM structure_run_activity_links AS link
             JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                AND definition.run_id=link.run_id AND definition.work_key=link.work_key
             WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                AND link.event_sequence>?4 AND link.event_sequence<=?5
             ORDER BY link.event_sequence LIMIT ?6",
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
            let activity_run_id: String = row.get(1)?;
            let work_key: String = row.get(2)?;
            let json: String = row.get(3)?;
            let record = self.activity_at(
                key,
                attempt_id,
                &activity_run_id,
                &work_key,
                &json,
                page.high_water(),
            )?;
            let checkpoint_bytes = record
                .checkpoint
                .as_ref()
                .map(|checkpoint| {
                    super::storage::encode(&checkpoint.payload).map(|json| json.len())
                })
                .transpose()?
                .unwrap_or(0);
            let activity_bytes = super::storage::encode(&record.registration.activity)?.len();
            if !page.push(
                sequence,
                record,
                json.len() + checkpoint_bytes + activity_bytes,
            )? {
                break;
            }
        }
        Ok(page.finish())
    }

    fn activity_at(
        &self,
        key: &RunKey,
        attempt_id: &str,
        activity_run_id: &str,
        work_key: &str,
        json: &str,
        high_water: u64,
    ) -> RunRepoResult<RunActivity> {
        let mut activity = StructureActivityRepo::<M>::from_conn(self.conn)
            .get(&key.case_id, activity_run_id, work_key)?
            .ok_or(RunRepoError::NotFound)?;
        let event: Option<String> = self
            .conn
            .query_row(
                "SELECT event_json FROM structure_run_events
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4 AND sequence<=?5
                AND json_extract(event_json,'$.kind')='activity_state_changed'
             ORDER BY sequence DESC LIMIT 1",
                params![key.case_id, key.run_id, attempt_id, work_key, high_water],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(event) = event {
            match serde_json::from_str(&event)? {
                RunEvent::ActivityStateChanged {
                    state,
                    receipt,
                    failure,
                    ..
                } => {
                    activity.state = state;
                    activity.output_receipt = receipt;
                    activity.failure = failure;
                }
                _ => return Err(RunRepoError::Invalid("activity state event")),
            }
        } else {
            activity.state = ActivityState::Pending;
            activity.output_receipt = None;
            activity.failure = None;
        }
        activity.validate()?;
        Ok(RunActivity {
            registration: RunActivityRegistration {
                activity,
                definition: serde_json::from_str(json)?,
                dependencies: self.dependencies(key, work_key)?,
            },
            checkpoint: self.checkpoint_at(key, attempt_id, work_key, high_water)?,
        })
    }
}
