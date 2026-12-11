use domain::evidence_lineage::ExecutionEvidenceLink;
use domain::structure::{ActivitySubject, SourceRevisionRef, TargetCoverage, WorkIdentity};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;

use super::{storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ExecutionActivity {
    pub work: WorkIdentity,
    pub subject: ActivitySubject,
    pub requested_coverage: Option<TargetCoverage>,
    pub parameters: serde_json::Value,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RangeSource {
    pub source: SourceRevisionRef,
    pub target_size: u64,
}

impl EvidenceLineageRepo<'_> {
    pub(super) fn execution_activity(
        &self,
        link: &ExecutionEvidenceLink,
    ) -> LineageRepoResult<ExecutionActivity> {
        let row: Option<(String, String)> = self.conn.query_row(
            "SELECT activity.target_id,definition.definition_json
             FROM structure_run_activity_links AS link
             JOIN structure_activities AS activity ON activity.case_id=link.case_id
                AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
             JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                AND definition.run_id=link.run_id AND definition.work_key=link.work_key
             WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3 AND link.work_key=?4
                AND activity.attempt_id=?3 AND activity.owner_id=?5 AND activity.state='succeeded'
                AND activity.output_receipt=?6",
            params![
                link.subject().case_id(), link.run_id(), link.attempt().attempt_id,
                link.work_key(), link.attempt().owner, link.verification().receipt().id(),
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?;
        let (target_id, json) =
            row.ok_or(LineageRepoError::Binding("successful execution activity"))?;
        let activity: ExecutionActivity = storage::decode(&json)?;
        activity
            .subject
            .validate_coverage(activity.requested_coverage.as_ref())
            .map_err(|_| LineageRepoError::Invalid("activity subject coverage"))?;
        if activity
            .subject
            .identity()
            .map_err(|_| LineageRepoError::Invalid("activity subject"))?
            != target_id
        {
            return Err(LineageRepoError::Binding("activity subject identity"));
        }
        Ok(activity)
    }

    pub(super) fn range_source(
        &self,
        link: &ExecutionEvidenceLink,
        activity: &ExecutionActivity,
    ) -> LineageRepoResult<RangeSource> {
        if !activity.parameters.is_null() {
            return Ok(serde_json::from_value(activity.parameters.clone())?);
        }
        let target_id = activity
            .subject
            .target()
            .ok_or(LineageRepoError::Binding("range activity selector"))?
            .identity()
            .map_err(|_| LineageRepoError::Invalid("activity target"))?;
        let json: Option<String> = self.conn.query_row(
            "SELECT definition.definition_json FROM structure_run_activity_links AS link
             JOIN structure_activities AS producer ON producer.case_id=link.case_id
                AND producer.run_id=link.activity_run_id AND producer.work_key=link.work_key
             JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                AND definition.run_id=link.run_id AND definition.work_key=link.work_key
             WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                AND producer.owner_id=?4 AND producer.attempt_id=?3 AND producer.state='succeeded'
                AND producer.output_receipt=?5 AND producer.target_id=?6
                AND json_type(definition.definition_json,'$.parameters.source')='object'
             ORDER BY link.event_sequence LIMIT 1",
            params![
                link.subject().case_id(),link.run_id(),link.attempt().attempt_id,
                link.attempt().owner,link.verification().receipt().id(),target_id,
            ],
            |row| row.get(0),
        ).optional()?;
        let producer: ExecutionActivity =
            storage::decode(&json.ok_or(LineageRepoError::Binding("range proof producer"))?)?;
        if producer.subject != activity.subject
            || producer.requested_coverage != activity.requested_coverage
        {
            return Err(LineageRepoError::Binding(
                "range consumer requested coverage",
            ));
        }
        Ok(serde_json::from_value(producer.parameters)?)
    }
}
