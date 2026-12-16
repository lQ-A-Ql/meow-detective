use domain::structure::{ActivityState, RunOwner, SourceRevisionRef, TargetResult, TargetStatus};
use rusqlite::{params, OptionalExtension};

use super::{RunRepoError, RunRepoResult, StructureRunRepo};
use crate::repositories::structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn has_published_inventory(
        &self,
        owner: &RunOwner,
        work_key: &str,
        definition_sha256: &str,
        target_id: &str,
        source: &SourceRevisionRef,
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
        let activity = self
            .get_activity(&owner.key, &attempt, work_key)?
            .ok_or(RunRepoError::NotFound)?
            .registration
            .activity;
        if activity.state != ActivityState::Succeeded
            || activity.definition_sha256 != definition_sha256
            || activity.target_id != target_id
            || self
                .activity_unavailability(&owner.key, &attempt, work_key)?
                .is_some()
        {
            return Ok(false);
        }
        let receipt = activity
            .output_receipt
            .ok_or(RunRepoError::Invalid("inventory activity receipt"))?;
        if !self.inventory_output_matches(&owner.key, &attempt, work_key, target_id, &receipt)? {
            return Ok(false);
        }
        let prior = self
            .get_attempt(&owner.key, &attempt)?
            .ok_or(RunRepoError::NotFound)?;
        let stored = StructureReceiptRepo::<M>::from_conn(self.conn)
            .get_for_run(&prior.owner, &receipt)?
            .ok_or(RunRepoError::Invalid("inventory receipt association"))?;
        let StoredStructureReceipt::Snapshot(stored) = stored else {
            return Err(RunRepoError::Invalid("inventory receipt kind"));
        };
        if &stored.source_revision != source || source.case_id != owner.key.case_id {
            return Err(RunRepoError::Invalid("inventory receipt source"));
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

    fn inventory_output_matches(
        &self,
        key: &domain::structure::RunKey,
        attempt: &str,
        work_key: &str,
        target_id: &str,
        receipt: &str,
    ) -> RunRepoResult<bool> {
        let checkpoint = self
            .get_checkpoint(key, attempt, work_key, receipt)?
            .ok_or(RunRepoError::Invalid("inventory output checkpoint"))?;
        let targets: Vec<TargetResult> =
            serde_json::from_value(checkpoint.payload["targetResults"].clone())?;
        let [target] = targets.as_slice() else {
            return Err(RunRepoError::Invalid("inventory output target"));
        };
        target
            .validate()
            .map_err(|_| RunRepoError::Invalid("inventory output target"))?;
        Ok(checkpoint.payload["kind"] == "snapshot"
            && checkpoint.payload["nativeKind"] == "namespace"
            && target.target_id == target_id
            && target.status == TargetStatus::Verified
            && target.evidence_ids.contains(receipt))
    }
}
