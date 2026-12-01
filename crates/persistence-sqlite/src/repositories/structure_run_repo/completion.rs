use std::collections::BTreeSet;

use domain::structure::{RunOwner, RunState, TargetSelector};
use rusqlite::params;

use super::{RunRepoError, RunRepoResult, StructureRunRepo};

impl StructureRunRepo<'_> {
    pub(super) fn require_finishable(&self, owner: &RunOwner, next: RunState) -> RunRepoResult<()> {
        if !matches!(
            next,
            RunState::Succeeded | RunState::Partial | RunState::Failed
        ) {
            return Ok(());
        }
        let (total, verified, partial): (u64, u64, u64) = self.conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(json_extract(result_json,'$.status')='verified'),0),
                    COALESCE(SUM(json_extract(result_json,'$.status')='partial'),0)
             FROM structure_run_targets AS target
             WHERE target.case_id=?1 AND target.run_id=?2 AND target.attempt_id=?3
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
        let input_failures: u64 = self.conn.query_row(
            "SELECT COUNT(*) FROM structure_run_inputs
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4
                AND result_kind='failed'",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id
            ],
            |row| row.get(0),
        )?;
        let valid = match next {
            RunState::Succeeded => total > 0 && total == verified && input_failures == 0,
            RunState::Partial => (total > verified || input_failures > 0) && verified + partial > 0,
            RunState::Failed => verified + partial == 0,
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
                    AND CASE
                        WHEN json_type(definition.definition_json,'$.kind') IS NULL THEN NOT EXISTS(
                            SELECT 1 FROM structure_run_targets AS target
                            WHERE target.case_id=link.case_id AND target.run_id=link.run_id
                                AND target.attempt_id=link.attempt_id AND target.target_id=activity.target_id
                        )
                        WHEN json_extract(definition.definition_json,'$.kind')='source_bootstrap' THEN NOT EXISTS(
                            SELECT 1 FROM structure_run_inputs AS input
                            WHERE input.case_id=link.case_id AND input.run_id=link.run_id
                                AND input.attempt_id=link.attempt_id AND input.owner_id=?4
                                AND input.work_key=link.work_key
                                AND input.input_subject_id=activity.target_id
                                AND input.definition_sha256=activity.definition_sha256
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
        let run = self.get(&owner.key)?.ok_or(RunRepoError::NotFound)?;
        let Some(targets) = run.registration.request.payload.get("targets") else {
            return Ok(BTreeSet::new());
        };
        let targets: Vec<TargetSelector> = serde_json::from_value(targets.clone())?;
        if targets.len() > 4096 {
            return Err(RunRepoError::Limit("selected targets"));
        }
        targets
            .into_iter()
            .map(|target| {
                target
                    .identity()
                    .map_err(|_| RunRepoError::Invalid("selected target identity"))
            })
            .collect()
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
