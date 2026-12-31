use std::collections::BTreeSet;

use domain::structure::{RunOwner, RunState};
use rusqlite::params;

use crate::repositories::structure_run_control_repo::StructureRunControlRepo;

use super::{RunRepoError, RunRepoResult, StructureRunRepo};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub(super) fn require_finishable(&self, owner: &RunOwner, next: RunState) -> RunRepoResult<()> {
        if !matches!(
            next,
            RunState::Succeeded | RunState::Partial | RunState::Failed
        ) {
            return Ok(());
        }
        let (mut total, mut verified, mut partial): (u64, u64, u64) = self.conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(json_extract(result_json,'$.status')='verified'),0),
                    COALESCE(SUM(json_extract(result_json,'$.status')='partial'),0)
             FROM structure_run_targets AS target
             WHERE target.case_id=?1 AND target.run_id=?2 AND target.attempt_id=?3
                AND (
                    NOT EXISTS(SELECT 1 FROM structure_run_attempt_selections
                        WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
                    OR EXISTS(
                        SELECT 1 FROM structure_run_attempt_selections AS selection,
                            json_each(selection.target_ids_json) AS selected
                        WHERE selection.case_id=?1 AND selection.run_id=?2 AND selection.attempt_id=?3
                            AND selected.value=target.target_id
                    )
                    OR EXISTS(
                        SELECT 1 FROM structure_run_selection_members AS member
                        JOIN structure_run_activity_links AS link ON link.case_id=member.case_id
                            AND link.run_id=member.run_id AND link.attempt_id=member.attempt_id
                            AND link.work_key=member.member_id
                        JOIN structure_activities AS activity ON activity.case_id=link.case_id
                            AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
                        WHERE member.case_id=?1 AND member.run_id=?2 AND member.attempt_id=?3
                            AND member.member_kind='work' AND activity.target_id=target.target_id
                    )
                )
                AND NOT EXISTS(
                    SELECT 1 FROM structure_run_activity_links AS link
                    JOIN structure_run_activity_definitions AS definition
                        ON definition.case_id=link.case_id AND definition.run_id=link.run_id
                            AND definition.work_key=link.work_key
                    WHERE link.case_id=target.case_id AND link.run_id=target.run_id
                        AND link.attempt_id=target.attempt_id
                        AND json_extract(definition.definition_json,'$.kind')='source_bootstrap'
                        AND json_extract(definition.definition_json,'$.inputSubjectId')=target.target_id
                )",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let (sources, succeeded, partial_sources, source_failures) =
            self.source_completion_counts(owner)?;
        total += sources;
        verified += succeeded;
        partial += partial_sources;
        let input_failures = self.required_input_failure_count(owner)?;
        let (goal_verified, goal_incomplete) = self.goal_completion_counts(owner)?;
        let valid = match next {
            RunState::Succeeded => {
                (total > 0 || goal_verified > 0)
                    && total == verified
                    && input_failures == 0
                    && source_failures == 0
                    && goal_incomplete == 0
            }
            RunState::Partial => {
                (total > verified
                    || input_failures > 0
                    || source_failures > 0
                    || goal_incomplete > 0)
                    && (verified + partial > 0 || goal_verified > 0)
            }
            RunState::Failed => verified + partial == 0 && goal_verified == 0,
            _ => unreachable!(),
        };
        if !valid {
            return Err(RunRepoError::Invalid(
                "run outcome disagrees with persisted content and input results",
            ));
        }
        self.require_selected_results(owner)?;
        if matches!(next, RunState::Succeeded | RunState::Partial) {
            self.require_submitted_input_results(owner)?;
            self.require_activity_results(owner)?;
            self.require_no_active_work(owner)?;
        }
        Ok(())
    }

    fn required_input_failure_count(&self, owner: &RunOwner) -> RunRepoResult<u64> {
        let inputs = StructureRunControlRepo::<M>::from_conn(self.conn)
            .required_input_source_ids(owner)
            .map_err(|error| error.into_run_error())?;
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM structure_run_inputs
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4
                AND result_kind='failed'
                AND json_extract(definition_json,'$.bootstrap.input.sourceId') IN (
                    SELECT value FROM json_each(?5)
                )",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                serde_json::to_string(&inputs)?,
            ],
            |row| row.get(0),
        )?)
    }

    fn source_completion_counts(&self, owner: &RunOwner) -> RunRepoResult<(u64, u64, u64, u64)> {
        let (total, complete, partial, failures, missing, missing_processing): (u64, u64, u64, u64, u64, u64) =
            self.conn.query_row(
            "WITH source_work AS (
                SELECT activity.state,
                    json_type(checkpoint.checkpoint_json,'$.sourceComplete') AS completeness,
                    json_type(checkpoint.checkpoint_json,'$.processingComplete') AS processing_completeness,
                    json_extract(definition.definition_json,'$.work.adapterId') AS adapter,
                    availability.checkpoint_id IS NOT NULL AS unavailable,
                    (json_array_length(json_extract(run.request_json,'$.targets'))=0
                        AND EXISTS(SELECT 1 FROM json_each(run.request_json,'$.goals') WHERE value='inventory')
                        AND (json_type(checkpoint.checkpoint_json,'$.sourceComplete') IN ('true','false')
                            OR json_extract(definition.definition_json,'$.stage')='atomic_publication'
                            OR json_extract(definition.definition_json,'$.work.operationId') IN
                                ('build-source-catalog','build-block-source-catalog','build-namespace-source-catalog'))
                    ) AS final_output
                FROM structure_run_activity_links AS link
                JOIN structure_runs AS run ON run.case_id=link.case_id AND run.run_id=link.run_id
                JOIN structure_activities AS activity ON activity.case_id=link.case_id
                    AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
                JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                    AND definition.run_id=link.run_id AND definition.work_key=link.work_key
                LEFT JOIN structure_run_activity_checkpoints AS checkpoint ON checkpoint.case_id=link.case_id
                    AND checkpoint.run_id=link.run_id AND checkpoint.attempt_id=link.attempt_id
                    AND checkpoint.work_key=link.work_key AND checkpoint.checkpoint_id=activity.output_receipt
                LEFT JOIN structure_run_activity_checkpoints AS availability ON availability.case_id=link.case_id
                    AND availability.run_id=link.run_id AND availability.attempt_id=link.attempt_id
                    AND availability.work_key=link.work_key
                    AND json_extract(availability.checkpoint_json,'$.kind')='activity_unavailable'
                    AND json_extract(availability.checkpoint_json,'$.outputReceipt')=activity.output_receipt
                    AND json_extract(availability.checkpoint_json,'$.definitionBlake3')=activity.definition_blake3
                WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                    AND json_type(definition.definition_json,'$.kind') IS NULL
                    AND json_extract(definition.definition_json,'$.subject.kind') IN ('source','input_set')
                    AND (
                        NOT EXISTS(SELECT 1 FROM structure_run_attempt_selections
                            WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
                        OR EXISTS(SELECT 1 FROM structure_run_selection_members
                            WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                                AND member_kind='work' AND member_id=link.work_key)
                    )
             )
             SELECT COALESCE(SUM(final_output),0),
                COALESCE(SUM(final_output AND state='succeeded' AND completeness='true' AND NOT unavailable),0),
                COALESCE(SUM(final_output AND state='succeeded' AND completeness='false' AND NOT unavailable),0),
                COALESCE(SUM(state IN ('failed','blocked','cancelled') OR unavailable
                    OR (state='succeeded' AND processing_completeness='false')),0),
                COALESCE(SUM(final_output AND state='succeeded'
                    AND (completeness IS NULL OR completeness NOT IN ('true','false'))),0),
                COALESCE(SUM(adapter='native-processing' AND state='succeeded'
                    AND (processing_completeness IS NULL OR processing_completeness NOT IN ('true','false'))),0)
             FROM source_work",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
        )?;
        if missing > 0 {
            return Err(RunRepoError::Invalid(
                "successful source publication has no completeness checkpoint",
            ));
        }
        if missing_processing > 0 {
            return Err(RunRepoError::Invalid(
                "successful native processing has no completeness checkpoint",
            ));
        }
        Ok((total, complete, partial, failures))
    }

    fn require_selected_results(&self, owner: &RunOwner) -> RunRepoResult<()> {
        let selected = serde_json::to_string(&self.selected_target_ids(owner)?)?;
        let missing: bool = self.conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM json_each(?4) AS selected
                WHERE NOT EXISTS(
                    SELECT 1 FROM structure_run_targets AS target
                    WHERE target.case_id=?1 AND target.run_id=?2 AND target.attempt_id=?3
                        AND target.target_id=selected.value
                )
             )",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                selected
            ],
            |row| row.get(0),
        )?;
        if missing {
            return Err(RunRepoError::Invalid(
                "selected target has no persisted result",
            ));
        }
        Ok(())
    }

    fn require_activity_results(&self, owner: &RunOwner) -> RunRepoResult<()> {
        let missing: bool = self.conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM structure_run_activity_links AS link
                JOIN structure_activities AS activity ON activity.case_id=link.case_id
                    AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
                JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                    AND definition.run_id=link.run_id AND definition.work_key=link.work_key
                WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                    AND (
                        NOT EXISTS(SELECT 1 FROM structure_run_attempt_selections
                            WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
                        OR EXISTS(SELECT 1 FROM structure_run_selection_members
                            WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                                AND member_kind='work' AND member_id=link.work_key)
                        OR (json_extract(definition.definition_json,'$.kind')='source_bootstrap'
                            AND EXISTS(SELECT 1 FROM structure_run_selection_members
                                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                                    AND member_kind='input'
                                    AND member_id=json_extract(definition.definition_json,'$.bootstrap.input.sourceId')))
                    )
                    AND CASE
                        WHEN json_type(definition.definition_json,'$.kind') IS NULL
                            AND json_extract(definition.definition_json,'$.subject.kind')='target' THEN NOT EXISTS(
                            SELECT 1 FROM structure_run_targets AS target
                            WHERE target.case_id=link.case_id AND target.run_id=link.run_id
                                AND target.attempt_id=link.attempt_id AND target.target_id=activity.target_id
                            UNION ALL
                            SELECT 1 FROM structure_run_events AS support
                            WHERE support.case_id=link.case_id AND support.run_id=link.run_id
                                AND support.attempt_id=link.attempt_id AND support.work_key=link.work_key
                                AND json_extract(support.event_json,'$.kind')='goal_support_recorded'
                                AND json_extract(support.event_json,'$.goal')='analyze'
                        )
                        WHEN json_type(definition.definition_json,'$.kind') IS NULL
                            AND json_extract(definition.definition_json,'$.subject.kind') IN ('source','input_set')
                            THEN activity.state NOT IN ('succeeded','failed','blocked','cancelled')
                                OR (activity.state='succeeded' AND NOT EXISTS(
                                    SELECT 1 FROM structure_receipts AS receipt
                                    WHERE receipt.case_id=link.case_id AND receipt.run_id=link.run_id
                                        AND receipt.attempt_id=link.attempt_id AND receipt.owner_id=?4
                                        AND receipt.receipt_id=activity.output_receipt
                                        AND receipt.receipt_kind='snapshot'
                                        AND json_extract(receipt.receipt_json,'$.receipt.targetId')=activity.target_id
                                        AND json_extract(receipt.receipt_json,'$.receipt.inputCapabilityIds')=activity.input_capability_ids_json
                                ))
                                OR (activity.state IN ('failed','blocked','cancelled') AND activity.failure_json IS NULL)
                        WHEN json_extract(definition.definition_json,'$.kind')='source_bootstrap' THEN NOT EXISTS(
                            SELECT 1 FROM structure_run_inputs AS input
                            WHERE input.case_id=link.case_id AND input.run_id=link.run_id
                                AND input.attempt_id=link.attempt_id AND input.owner_id=?4
                                AND input.work_key=link.work_key
                                AND input.input_subject_id=activity.target_id
                    AND input.definition_blake3=activity.definition_blake3
                                AND input.ticket_id=json_extract(definition.definition_json,'$.bootstrap.input.ticketId')
                        )
                        ELSE 1
                    END
             )",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id, owner.owner_id],
            |row| row.get(0),
        )?;
        if missing {
            return Err(RunRepoError::Invalid(
                "registered activity has no persisted result",
            ));
        }
        Ok(())
    }

    fn selected_target_ids(&self, owner: &RunOwner) -> RunRepoResult<BTreeSet<String>> {
        StructureRunControlRepo::<M>::from_conn(self.conn)
            .selected_target_ids(owner)
            .map_err(|error| error.into_run_error())
    }

    fn require_no_active_work(&self, owner: &RunOwner) -> RunRepoResult<()> {
        let unfinished: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM structure_run_activity_links AS link
             JOIN structure_activities AS activity ON activity.case_id=link.case_id
                AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
             WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                AND activity.state IN ('pending','ready','admitted','running'))",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
            |row| row.get(0),
        )?;
        if unfinished {
            return Err(RunRepoError::Invalid("run still has unfinished activities"));
        }
        Ok(())
    }
}
