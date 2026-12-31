use domain::structure::RunKey;
use rusqlite::{params, OptionalExtension};

use super::{storage, RunRecord, RunRepoResult, StructureRunRepo};

const LATEST_FOR_SOURCE: &str = "
WITH current_source AS (
    SELECT revision.revision,
        json_extract(revision.content_json,'$.acquisitionId') AS acquisition_id
    FROM data_sources AS source
    JOIN source_revisions AS revision ON revision.source_id=source.id
    WHERE source.case_id=?1 AND source.id=?2
    ORDER BY revision.revision DESC LIMIT 1
), captures AS (
    SELECT run.case_id,run.run_id,json_extract(input.value,'$.capture') AS capture
    FROM structure_runs AS run,json_each(run.request_json,'$.inputs') AS input
    WHERE run.case_id=?1 AND json_extract(input.value,'$.kind')='registered'
    UNION ALL
    SELECT input.case_id,input.run_id,json_extract(input.result_json,'$.receipt.capture')
    FROM structure_run_inputs AS input
    WHERE input.case_id=?1 AND input.result_kind IN ('frozen','observed')
    UNION ALL
    SELECT run.case_id,run.run_id,json_extract(member.value,'$.capture')
    FROM structure_runs AS run
    JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
        AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
        AND attempt.owner_id=run.owner_id
    JOIN structure_run_activity_links AS link ON link.case_id=attempt.case_id
        AND link.run_id=attempt.run_id AND link.attempt_id=attempt.attempt_id
        AND link.activity_run_id=attempt.activity_run_id
    JOIN structure_activities AS activity ON activity.case_id=link.case_id
        AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
        AND activity.attempt_id=attempt.attempt_id AND activity.owner_id=attempt.owner_id
    JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
        AND definition.run_id=link.run_id AND definition.work_key=link.work_key
    CROSS JOIN json_each(CASE json_extract(definition.definition_json,'$.subject.kind')
        WHEN 'source' THEN json_array(json_extract(definition.definition_json,'$.subject'))
        WHEN 'input_set' THEN json_extract(definition.definition_json,'$.subject.revision.members')
        ELSE '[]' END) AS member
    WHERE run.case_id=?1
), related AS (
    SELECT capture.case_id,capture.run_id FROM captures AS capture
    WHERE json_extract(capture.capture,'$.source.caseId')=?1
        AND json_extract(capture.capture,'$.source.sourceId')=?2
        AND EXISTS(
            SELECT 1 FROM current_source AS current
            WHERE current.revision=json_extract(capture.capture,'$.source.revision')
                AND current.acquisition_id=json_extract(capture.capture,'$.acquisitionId')
        )
    UNION ALL
    SELECT run.case_id,run.run_id
    FROM structure_runs AS run,json_each(run.request_json,'$.inputs') AS input
    JOIN structure_intakes AS intake ON intake.case_id=run.case_id
        AND intake.ticket_id=json_extract(input.value,'$.intake.ticketId')
        AND intake.source_id=json_extract(input.value,'$.intake.sourceId')
        AND intake.acquisition_id=json_extract(input.value,'$.intake.acquisitionId')
        AND intake.request_sha256=run.request_sha256
    WHERE run.case_id=?1 AND json_extract(input.value,'$.kind')='intake'
        AND json_extract(input.value,'$.intake.caseId')=?1 AND intake.source_id=?2
        AND intake.state IN ('pending','failed')
        AND (NOT EXISTS(SELECT 1 FROM current_source) OR EXISTS(
            SELECT 1 FROM current_source AS current
            WHERE current.acquisition_id=intake.acquisition_id
        ))
        AND NOT EXISTS(
            SELECT 1 FROM structure_run_inputs AS completed
            WHERE completed.case_id=run.case_id AND completed.run_id=run.run_id
                AND completed.ticket_id=intake.ticket_id
                AND completed.result_kind IN ('frozen','observed')
        )
)
SELECT run.run_id FROM structure_runs AS run
JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
    AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
    AND attempt.owner_id=run.owner_id
WHERE run.case_id=?1 AND EXISTS(
    SELECT 1 FROM related WHERE related.case_id=run.case_id AND related.run_id=run.run_id
)
AND NOT EXISTS(SELECT 1 FROM data_sources WHERE id=?2 AND case_id<>?1)
ORDER BY (run.state IN ('queued','running')) DESC,attempt.rowid DESC,run.rowid DESC
LIMIT 1";

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    /// Reads persisted source associations without renewing evidence access.
    pub fn find_latest_for_source(
        &self,
        case_id: &str,
        source_id: &str,
    ) -> RunRepoResult<Option<RunRecord>> {
        storage::label(case_id)?;
        storage::label(source_id)?;
        let transaction = self
            .conn
            .is_autocommit()
            .then(|| self.conn.unchecked_transaction())
            .transpose()?;
        let run_id: Option<String> = self
            .conn
            .query_row(LATEST_FOR_SOURCE, params![case_id, source_id], |row| {
                row.get(0)
            })
            .optional()?;
        let run = match run_id {
            Some(run_id) => self.get(&RunKey {
                case_id: case_id.into(),
                run_id,
            })?,
            None => None,
        };
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(run)
    }
}
