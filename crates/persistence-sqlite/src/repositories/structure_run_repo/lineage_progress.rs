use domain::structure::RunOwner;
use rusqlite::{params, OptionalExtension};

use super::{storage, RunRepoResult, StructureRunRepo};

/// Lifecycle of the canonical output bound to one exact activity attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityLineageState {
    Recoverable,
    Leased { until_ms: u64 },
    Complete,
}

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn target_lineage_pending(&self, owner: &RunOwner, target_id: &str) -> RunRepoResult<bool> {
        owner.validate()?;
        storage::label(target_id)?;
        let mut statement = self.conn.prepare_cached(
            "SELECT link.work_key FROM structure_run_activity_links AS link
             JOIN structure_activities AS activity ON activity.case_id=link.case_id
                AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
             WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                AND activity.owner_id=?4 AND activity.target_id=?5",
        )?;
        let mut rows = statement.query(params![
            owner.key.case_id,
            owner.key.run_id,
            owner.attempt_id,
            owner.owner_id,
            target_id,
        ])?;
        while let Some(row) = rows.next()? {
            let work_key: String = row.get(0)?;
            if self.activity_lineage_pending(owner, &work_key)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn activity_lineage_pending(
        &self,
        owner: &RunOwner,
        work_key: &str,
    ) -> RunRepoResult<bool> {
        Ok(matches!(
            self.activity_lineage_state(owner, work_key)?,
            Some(ActivityLineageState::Recoverable | ActivityLineageState::Leased { .. })
        ))
    }

    pub fn activity_lineage_state(
        &self,
        owner: &RunOwner,
        work_key: &str,
    ) -> RunRepoResult<Option<ActivityLineageState>> {
        owner.validate()?;
        storage::label(work_key)?;
        let state: Option<(String, Option<u64>)> = self.conn.prepare_cached(
            "SELECT intent.state, intent.lease_until_ms
                FROM structure_run_activity_checkpoints AS checkpoint
                    INDEXED BY idx_structure_run_checkpoint_latest
                JOIN lineage_projection_intents AS intent ON intent.case_id=checkpoint.case_id
                    AND intent.intent_id=json_extract(checkpoint.checkpoint_json,'$.intentId')
                    AND intent.assertion_version_id=json_extract(checkpoint.checkpoint_json,'$.assertionVersionId')
                JOIN provenance_assertion_versions AS assertion ON assertion.case_id=intent.case_id
                    AND assertion.version_id=intent.assertion_version_id
                WHERE checkpoint.case_id=?1 AND checkpoint.run_id=?2 AND checkpoint.attempt_id=?3
                    AND checkpoint.work_key=?4
                    AND checkpoint.checkpoint_id='lineage:'||intent.intent_id
                    AND intent.projection=?6
                    AND json_extract(checkpoint.checkpoint_json,'$.caseId')=?1
                    AND json_extract(assertion.version_json,'$.definition.payload.manifestSha256')
                        =json_extract(checkpoint.checkpoint_json,'$.manifestSha256')
                    AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.owner.key.caseId')=?1
                    AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.owner.key.runId')=?2
                    AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.owner.attemptId')=?3
                    AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.owner.ownerId')=?5
                    AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.workKey')=?4
                ORDER BY CASE intent.state WHEN 'completed' THEN 2 WHEN 'running' THEN 1 ELSE 0 END,
                    intent.lease_until_ms
                LIMIT 1",
        )?.query_row(
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id, work_key,
                owner.owner_id, crate::repositories::evidence_lineage_repo::NATIVE_EXECUTION_PROJECTION],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?;
        match state.as_ref().map(|(state, until)| (state.as_str(), until)) {
            None => Ok(None),
            Some(("pending" | "failed", None)) => Ok(Some(ActivityLineageState::Recoverable)),
            Some(("running", Some(until_ms))) => Ok(Some(ActivityLineageState::Leased {
                until_ms: *until_ms,
            })),
            Some(("completed", None)) => Ok(Some(ActivityLineageState::Complete)),
            _ => Err(super::RunRepoError::Invalid("activity lineage state")),
        }
    }
}
