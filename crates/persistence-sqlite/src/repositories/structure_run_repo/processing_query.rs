use domain::structure::RunKey;
use rusqlite::{params, OptionalExtension};

use super::{storage, RunRecord, RunRepoError, RunRepoResult, StructureRunRepo};

const PROCESSING_REQUEST: &str = "json_type(run.request_json,'$.importOptions') IS NULL
     AND json_array_length(run.request_json,'$.inputs')=1
     AND json_extract(run.request_json,'$.inputs[0].kind')='registered'
     AND json_extract(run.request_json,'$.inputs[0].capture.source.caseId')=run.case_id
     AND json_array_length(run.request_json,'$.targets')=0
     AND json_array_length(run.request_json,'$.goals')=1
     AND json_extract(run.request_json,'$.goals[0]')='analyze'
     AND json_array_length(run.request_json,'$.analysisProfiles')=1
     AND json_extract(run.request_json,'$.analysisProfiles[0]')
        IN ('native-artifacts','native-timeline','native-search')";

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn list_active_runs_for_source(
        &self,
        case_id: &str,
        source_id: &str,
        limit: u16,
    ) -> RunRepoResult<Vec<RunRecord>> {
        storage::label(case_id)?;
        storage::label(source_id)?;
        if limit == 0 || limit > 128 {
            return Err(RunRepoError::Limit("source run rows"));
        }
        let keys = self
            .conn
            .prepare(
                "SELECT run.run_id FROM structure_runs AS run
                 WHERE run.case_id=?1 AND run.state IN ('queued','running')
                   AND EXISTS (
                     SELECT 1 FROM json_each(run.request_json,'$.inputs') AS input
                     WHERE json_extract(input.value,'$.capture.source.sourceId')=?2
                        OR json_extract(input.value,'$.sourceId')=?2
                   )
                 ORDER BY run.rowid LIMIT ?3",
            )?
            .query_map(params![case_id, source_id, limit], |row| {
                Ok(RunKey {
                    case_id: case_id.into(),
                    run_id: row.get(0)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        keys.iter()
            .map(|key| self.get(key)?.ok_or(RunRepoError::NotFound))
            .collect()
    }

    /// Identify the lifecycle owner using the same persisted request contract
    /// as source-scoped cancellation and recovery.
    pub fn is_source_processing_run(&self, key: &RunKey) -> RunRepoResult<bool> {
        storage::label(&key.case_id)?;
        storage::label(&key.run_id)?;
        Ok(self.conn.query_row(
            &format!(
                "SELECT EXISTS (
                SELECT 1 FROM structure_runs AS run
                WHERE run.case_id=?1 AND run.run_id=?2 AND {PROCESSING_REQUEST}
            )"
            ),
            params![key.case_id, key.run_id],
            |row| row.get(0),
        )?)
    }

    pub fn find_processing_run(
        &self,
        case_id: &str,
        source_id: &str,
        profile_id: &str,
        active_only: bool,
    ) -> RunRepoResult<Option<RunRecord>> {
        storage::label(case_id)?;
        storage::label(source_id)?;
        storage::label(profile_id)?;
        let key = self
            .conn
            .query_row(
                &format!(
                    "SELECT run.run_id FROM structure_runs AS run
                     JOIN structure_run_attempts AS attempt
                        ON attempt.case_id=run.case_id AND attempt.run_id=run.run_id
                        AND attempt.attempt_id=run.current_attempt_id
                        AND attempt.owner_id=run.owner_id AND attempt.state=run.state
                     WHERE run.case_id=?1 AND {PROCESSING_REQUEST}
                        AND json_extract(run.request_json,'$.inputs[0].capture.source.sourceId')=?2
                        AND json_extract(run.request_json,'$.analysisProfiles[0]')=?3
                        AND (?4=0 OR run.state IN ('queued','running'))
                     ORDER BY (run.state IN ('queued','running')) DESC,run.rowid DESC LIMIT 1"
                ),
                params![case_id, source_id, profile_id, active_only],
                |row| {
                    Ok(RunKey {
                        case_id: case_id.into(),
                        run_id: row.get(0)?,
                    })
                },
            )
            .optional()?;
        key.map(|key| self.get(&key)?.ok_or(RunRepoError::NotFound))
            .transpose()
    }

    pub fn list_recoverable_processing_runs(
        &self,
        case_id: &str,
        after_run_id: Option<&str>,
        limit: u16,
    ) -> RunRepoResult<Vec<RunRecord>> {
        storage::label(case_id)?;
        if let Some(after) = after_run_id {
            storage::label(after)?;
        }
        if limit == 0 || limit > 128 {
            return Err(RunRepoError::Limit("processing recovery page rows"));
        }
        let keys = self
            .conn
            .prepare(&format!(
                "SELECT run.run_id FROM structure_runs AS run
                 WHERE run.case_id=?1 AND (?2 IS NULL OR run.run_id>?2)
                    AND run.state IN ('queued','running','interrupted')
                    AND {PROCESSING_REQUEST}
                 ORDER BY run.run_id LIMIT ?3"
            ))?
            .query_map(params![case_id, after_run_id, limit], |row| {
                Ok(RunKey {
                    case_id: case_id.into(),
                    run_id: row.get(0)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        keys.iter()
            .map(|key| self.get(key)?.ok_or(RunRepoError::NotFound))
            .collect()
    }

    pub fn processing_queue_full(&self, case_id: &str, limit: u16) -> RunRepoResult<bool> {
        storage::label(case_id)?;
        if limit == 0 || limit > 128 {
            return Err(RunRepoError::Limit("processing queue rows"));
        }
        let count: u16 = self.conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM (
                    SELECT 1 FROM structure_runs AS run
                    WHERE run.case_id=?1 AND run.state='queued' AND {PROCESSING_REQUEST}
                    LIMIT ?2
                 )"
            ),
            params![case_id, limit],
            |row| row.get(0),
        )?;
        Ok(count == limit)
    }
}
