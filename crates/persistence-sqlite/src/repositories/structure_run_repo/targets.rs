use domain::structure::{RunKey, RunOwner, RunState, TargetResult};
use rusqlite::{params, OptionalExtension};

use super::{
    pagination::QueryKind, storage, RunEvent, RunPage, RunPageRequest, RunRepoError, RunRepoResult,
    StructureRunRepo,
};

impl StructureRunRepo<'_> {
    pub fn has_published_inventory(
        &self,
        owner: &RunOwner,
        work_key: &str,
        definition_sha256: &str,
        target_id: &str,
    ) -> RunRepoResult<bool> {
        let prior: Option<String> = self
            .conn
            .query_row(
                "SELECT prior.attempt_id FROM structure_run_attempts current
             JOIN structure_run_attempts prior ON prior.case_id=current.case_id
                AND prior.run_id=current.run_id AND prior.attempt_number<current.attempt_number
             JOIN structure_run_activity_links link ON link.case_id=prior.case_id
                AND link.run_id=prior.run_id AND link.attempt_id=prior.attempt_id
             WHERE current.case_id=?1 AND current.run_id=?2 AND current.attempt_id=?3
                AND current.owner_id=?4 AND link.work_key=?5
             ORDER BY prior.attempt_number DESC LIMIT 1",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id,
                    work_key
                ],
                |row| row.get(0),
            )
            .optional()?;
        let Some(attempt) = prior else {
            return Ok(false);
        };
        let Some(target) = self.get_target(&owner.key, &attempt, target_id)? else {
            return Ok(false);
        };
        target
            .validate()
            .map_err(|_| RunRepoError::Invalid("target result"))?;
        if target.target_id != target_id
            || target.status != domain::structure::TargetStatus::Verified
        {
            return Ok(false);
        }
        let activity = self
            .get_activity(&owner.key, &attempt, work_key)?
            .ok_or(RunRepoError::NotFound)?
            .registration
            .activity;
        let Some(receipt) = activity.output_receipt else {
            return Ok(false);
        };
        if activity.definition_sha256 != definition_sha256
            || activity.target_id != target_id
            || !target.evidence_ids.contains(&receipt)
            || self
                .activity_unavailability(&owner.key, &attempt, work_key)?
                .is_some()
        {
            return Ok(false);
        }
        Ok(self.conn.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM structure_run_activity_checkpoints checkpoint
                JOIN lineage_projection_intents intent ON intent.case_id=checkpoint.case_id
                    AND intent.intent_id=json_extract(checkpoint.checkpoint_json,'$.intentId')
                    AND intent.assertion_version_id=json_extract(checkpoint.checkpoint_json,'$.assertionVersionId')
                JOIN provenance_assertion_versions assertion ON assertion.case_id=intent.case_id
                    AND assertion.version_id=intent.assertion_version_id
                WHERE checkpoint.case_id=?1 AND checkpoint.run_id=?2 AND checkpoint.attempt_id=?3
                    AND checkpoint.work_key=?4 AND checkpoint.checkpoint_id='lineage:' || intent.intent_id
                    AND intent.state='completed' AND intent.projection=?5
                    AND json_extract(assertion.version_json,'$.definition.payload.manifestSha256')
                        =json_extract(checkpoint.checkpoint_json,'$.manifestSha256')
                    AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.workKey')=?4
                    AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.owner.attemptId')=?3
                    AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.definitionSha256')=?7
                    AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.receipt.id')=?6
             )",
            params![owner.key.case_id, owner.key.run_id, attempt, work_key,
                crate::repositories::evidence_lineage_repo::NATIVE_EXECUTION_PROJECTION, receipt, definition_sha256],
            |row| row.get(0),
        )?)
    }

    pub fn record_target(&self, owner: &RunOwner, result: &TargetResult) -> RunRepoResult<bool> {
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
    ) -> RunRepoResult<bool> {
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
