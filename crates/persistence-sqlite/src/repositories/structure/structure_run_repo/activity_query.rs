use domain::structure::{ActivityState, RunKey};
use rusqlite::{params, OptionalExtension};

use super::super::structure_activity_repo::read_record;
use super::{
    pagination::QueryKind, storage, RunActivity, RunActivityRegistration, RunCheckpoint, RunEvent,
    RunPage, RunPageRequest, RunRepoError, RunRepoResult, StructureRunRepo,
};

// The first eleven columns are shared with the activity repository's decoder.
// Both historical lookups use the cursor's event ceiling, including on later pages.
const ACTIVITY_AT: &str = "SELECT a.case_id,a.run_id,a.work_key,a.attempt_id,a.owner_id,
    a.definition_blake3,a.input_capability_ids_json,a.target_id,a.state,a.output_receipt,a.failure_json,
    link.event_sequence,definition.definition_json,cp.checkpoint_id,cp.checkpoint_json,
    (SELECT event_json FROM structure_run_events e
     WHERE e.case_id=?1 AND e.run_id=?2 AND e.attempt_id=?3 AND e.work_key=link.work_key
        AND e.sequence<=?5 AND json_extract(e.event_json,'$.kind')='activity_state_changed'
     ORDER BY e.sequence DESC LIMIT 1),
    (SELECT json_group_array(dependency_key) FROM (
        SELECT dependency_key FROM structure_run_activity_dependencies d
        WHERE d.case_id=?1 AND d.run_id=?2 AND d.work_key=link.work_key LIMIT ?6))
    FROM structure_run_activity_links link
    JOIN structure_run_activity_definitions definition ON definition.case_id=link.case_id
        AND definition.run_id=link.run_id AND definition.work_key=link.work_key
    LEFT JOIN structure_activities a ON a.case_id=link.case_id
        AND a.run_id=link.activity_run_id AND a.work_key=link.work_key
    LEFT JOIN structure_run_activity_checkpoints cp ON cp.rowid=(
        SELECT c.rowid FROM structure_run_activity_checkpoints c
        WHERE c.case_id=?1 AND c.run_id=?2 AND c.attempt_id=?3 AND c.work_key=link.work_key
            AND c.event_sequence<=?5 ORDER BY c.event_sequence DESC LIMIT 1)
    WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3";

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
        let mut statement = self
            .conn
            .prepare_cached(&format!("{ACTIVITY_AT} AND link.work_key=?4"))?;
        let mut rows = statement.query(params![
            key.case_id,
            key.run_id,
            attempt_id,
            work_key,
            high_water,
            storage::MAX_DEPENDENCIES + 1,
        ])?;
        rows.next()?
            .map(|row| Self::activity_at(row).map(|(activity, _)| activity))
            .transpose()
    }

    pub fn list_activities(
        &self,
        key: &RunKey,
        attempt_id: &str,
        request: RunPageRequest,
    ) -> RunRepoResult<RunPage<RunActivity>> {
        let mut page = self.page(key, Some(attempt_id), QueryKind::Activities, request)?;
        let mut statement = self.conn.prepare_cached(&format!(
            "{ACTIVITY_AT} AND link.event_sequence>?4 AND link.event_sequence<=?5
             ORDER BY link.event_sequence LIMIT ?7"
        ))?;
        let mut rows = statement.query(params![
            key.case_id,
            key.run_id,
            attempt_id,
            page.after(),
            page.high_water(),
            storage::MAX_DEPENDENCIES + 1,
            page.query_limit(),
        ])?;
        while let Some(row) = rows.next()? {
            let sequence: u64 = row.get(11)?;
            let (record, definition_bytes) = Self::activity_at(row)?;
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
                definition_bytes + checkpoint_bytes + activity_bytes,
            )? {
                break;
            }
        }
        Ok(page.finish())
    }

    fn activity_at(row: &rusqlite::Row<'_>) -> RunRepoResult<(RunActivity, usize)> {
        if row.get_ref(0)? == rusqlite::types::ValueRef::Null {
            return Err(RunRepoError::NotFound);
        }
        let mut activity = read_record(row)?;
        activity.validate()?;
        let json: String = row.get(12)?;
        let checkpoint = match row.get::<_, Option<String>>(13)? {
            None => None,
            Some(checkpoint_id) => {
                storage::label(&checkpoint_id)?;
                let payload = serde_json::from_str(&row.get::<_, String>(14)?)?;
                storage::object(&payload)?;
                Some(RunCheckpoint {
                    checkpoint_id,
                    payload,
                })
            }
        };
        let event: Option<String> = row.get(15)?;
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
        let registration = RunActivityRegistration {
            activity,
            definition: serde_json::from_str(&json)?,
            dependencies: serde_json::from_str(&row.get::<_, String>(16)?)?,
        };
        if registration.dependencies.len() > storage::MAX_DEPENDENCIES {
            return Err(RunRepoError::Limit("activity dependencies"));
        }
        Ok((
            RunActivity {
                registration,
                checkpoint,
            },
            json.len(),
        ))
    }
}
