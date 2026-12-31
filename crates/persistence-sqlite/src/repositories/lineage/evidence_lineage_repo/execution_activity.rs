use domain::evidence_lineage::{ExecutionEvidenceLink, ReceiptKind};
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
    parameters: serde_json::Value,
    #[serde(skip)]
    pub range_source: Option<RangeSource>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RangeSource {
    pub source: SourceRevisionRef,
    pub target_size: u64,
}

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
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
        let mut activity: ExecutionActivity = storage::decode(&json)?;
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
        if link.verification().receipt().kind() == ReceiptKind::ReadVerification {
            let parameters = if activity.parameters.is_null() {
                self.range_producer_parameters(link, &activity, &target_id)?
            } else {
                activity.parameters.take()
            };
            activity.range_source = Some(serde_json::from_value(parameters)?);
        }
        Ok(activity)
    }

    fn range_producer_parameters(
        &self,
        link: &ExecutionEvidenceLink,
        activity: &ExecutionActivity,
        target_id: &str,
    ) -> LineageRepoResult<serde_json::Value> {
        let mut inputs = activity.work.input_capability_versions.iter();
        let (Some(input), None) = (inputs.next(), inputs.next()) else {
            return Err(LineageRepoError::Binding("range consumer input capability"));
        };
        let json: Option<String> = self.conn.prepare_cached(
            "SELECT definition.definition_json FROM structure_run_capabilities AS capability
             JOIN structure_run_activity_links AS link USING(case_id,run_id,attempt_id,work_key)
             JOIN structure_activities AS producer ON producer.case_id=link.case_id
                AND producer.run_id=link.activity_run_id AND producer.work_key=link.work_key
             JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                AND definition.run_id=link.run_id AND definition.work_key=link.work_key
             WHERE capability.case_id=?1 AND capability.run_id=?2 AND capability.attempt_id=?3
                AND capability.capability_id=?7 AND capability.checkpoint_id=?5
                AND producer.owner_id=?4 AND producer.attempt_id=?3 AND producer.state='succeeded'
                AND producer.output_receipt=capability.checkpoint_id AND producer.target_id=?6",
        )?.query_row(
            params![
                link.subject().case_id(),link.run_id(),link.attempt().attempt_id,
                link.attempt().owner,link.verification().receipt().id(),target_id,input,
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
        Ok(producer.parameters)
    }
}
