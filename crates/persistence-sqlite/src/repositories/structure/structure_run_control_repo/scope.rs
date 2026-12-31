use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, RunOwner, StructureInputRef, StructureSubmission, TargetStatus,
};
use rusqlite::{params, OptionalExtension};

use crate::repositories::structure_run_repo::{RunRecord, StructureRunRepo};

use super::{RunControlError, RunControlResult, RunControlScope, StructureRunControlRepo};

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    pub fn validate_request_scope(
        &self,
        owner: &RunOwner,
        scope: &RunControlScope,
    ) -> RunControlResult<()> {
        let run = self.current(owner)?;
        self.validate_scope(owner, &run, scope, false)
    }

    pub(super) fn validate_scope(
        &self,
        owner: &RunOwner,
        run: &RunRecord,
        scope: &RunControlScope,
        retry: bool,
    ) -> RunControlResult<()> {
        scope.validate()?;
        let RunControlScope::Targets { target_ids } = scope else {
            return Ok(());
        };
        let submission = self.submission(run)?;
        let requested = requested_targets(&submission)?;
        let aliases = self.input_aliases(owner, &submission)?;
        let selection = self.retry_intent(owner)?.map(|intent| intent.scope);
        for id in target_ids {
            if !requested.contains(id)
                && (!submission.targets.is_empty()
                    || !aliases.values().any(|source| source == id)
                        && !self.registered_subject(owner, id)?)
            {
                return Err(RunControlError::UnknownTarget);
            }
            if !retry
                && selection
                    .as_ref()
                    .is_some_and(|scope| !super::identity::selected(scope, id, &aliases))
            {
                return Err(RunControlError::UnknownTarget);
            }
            let canonical = aliases.get(id).map(String::as_str).unwrap_or(id);
            if retry && self.target_complete(owner, canonical)? {
                return Err(RunControlError::TargetComplete);
            }
        }
        Ok(())
    }

    fn registered_subject(&self, owner: &RunOwner, id: &str) -> RunControlResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM structure_run_activity_links AS link
                JOIN structure_run_activity_definitions AS definition
                    ON definition.case_id=link.case_id AND definition.run_id=link.run_id
                        AND definition.work_key=link.work_key
                JOIN structure_activities AS activity
                    ON activity.case_id=link.case_id AND activity.run_id=link.activity_run_id
                        AND activity.work_key=link.work_key
                WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                    AND activity.owner_id=?4 AND activity.target_id=?5
                    AND (json_extract(definition.definition_json,'$.subject.kind') IN ('source','target','input_set')
                        OR json_extract(definition.definition_json,'$.kind')='source_bootstrap')
            )",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id, owner.owner_id, id],
            |row| row.get(0),
        )?)
    }

    fn target_complete(&self, owner: &RunOwner, id: &str) -> RunControlResult<bool> {
        let repository = StructureRunRepo::<M>::from_conn(self.conn);
        if repository
            .goal_results(&owner.key, &owner.attempt_id)?
            .iter()
            .any(|result| result.consumer_id == id && result.status != TargetStatus::Verified)
        {
            return Ok(false);
        }
        let failed: bool = self.conn.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM structure_run_activity_links AS link
                JOIN structure_activities AS activity
                    ON activity.case_id=link.case_id AND activity.run_id=link.activity_run_id
                        AND activity.work_key=link.work_key
                JOIN structure_run_activity_definitions AS definition
                    ON definition.case_id=link.case_id AND definition.run_id=link.run_id
                        AND definition.work_key=link.work_key
                WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                    AND activity.target_id=?4
                    AND (activity.state IN ('failed','blocked','cancelled')
                        OR EXISTS (
                            SELECT 1 FROM structure_run_activity_checkpoints AS checkpoint
                            WHERE checkpoint.case_id=link.case_id AND checkpoint.run_id=link.run_id
                                AND checkpoint.attempt_id=link.attempt_id AND checkpoint.work_key=link.work_key
                                AND (
                                    json_extract(checkpoint.checkpoint_json,'$.kind')='activity_unavailable'
                                    OR (activity.state='succeeded'
                                        AND checkpoint.checkpoint_id=activity.output_receipt
                                        AND json_extract(definition.definition_json,'$.subject.kind')='source'
                                        AND json_extract(definition.definition_json,'$.work.adapterId')='native-processing'
                                        AND json_type(checkpoint.checkpoint_json,'$.processingComplete')='false')
                                )
                        ))
            )",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id, id],
            |row| row.get(0),
        )?;
        if failed {
            return Ok(false);
        }
        if repository.target_lineage_pending(owner, id)? {
            return Ok(false);
        }
        if let Some(target) = StructureRunRepo::<M>::from_conn(self.conn).get_target(
            &owner.key,
            &owner.attempt_id,
            id,
        )? {
            return Ok(target.status == TargetStatus::Verified);
        }
        let attempt = repository
            .get_attempt(&owner.key, &owner.attempt_id)?
            .ok_or(RunControlError::InvalidRecord)?;
        if attempt.state == domain::structure::RunState::Interrupted {
            return Ok(false);
        }
        self.source_complete(owner, id)
    }

    fn source_complete(&self, owner: &RunOwner, id: &str) -> RunControlResult<bool> {
        let complete: Option<bool> = self
            .conn
            .query_row(
                "SELECT json_extract(checkpoint.checkpoint_json,'$.sourceComplete')
             FROM structure_run_activity_links AS link
             JOIN structure_activities AS activity
                ON activity.case_id=link.case_id AND activity.run_id=link.activity_run_id
                    AND activity.work_key=link.work_key
             JOIN structure_run_activity_checkpoints AS checkpoint
                ON checkpoint.case_id=link.case_id AND checkpoint.run_id=link.run_id
                    AND checkpoint.attempt_id=link.attempt_id AND checkpoint.work_key=link.work_key
                    AND checkpoint.checkpoint_id=activity.output_receipt
             WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                AND activity.target_id=?4 AND activity.state='succeeded'
                AND json_type(checkpoint.checkpoint_json,'$.sourceComplete') IN ('true','false')
             ORDER BY link.event_sequence DESC LIMIT 1",
                params![owner.key.case_id, owner.key.run_id, owner.attempt_id, id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(complete == Some(true))
    }
}

fn requested_targets(submission: &StructureSubmission) -> RunControlResult<BTreeSet<String>> {
    if !submission.targets.is_empty() {
        return submission
            .targets
            .iter()
            .map(|target| {
                target
                    .identity()
                    .map_err(|_| RunControlError::InvalidRecord)
            })
            .collect();
    }
    let mut ids = BTreeSet::new();
    for input in &submission.inputs {
        match input {
            StructureInputRef::Registered { capture } => {
                ids.insert(
                    canonical_identity("source-capture-v1", capture)
                        .map_err(|_| RunControlError::InvalidRecord)?,
                );
            }
            StructureInputRef::Intake { .. } => {
                ids.insert(
                    input
                        .identity()
                        .map_err(|_| RunControlError::InvalidRecord)?,
                );
            }
        }
    }
    Ok(ids)
}
